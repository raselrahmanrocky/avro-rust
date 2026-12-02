//! The engine contract and the Phase 0 implementation of it.

use avro_layout::{LayoutError, LayoutId};

use crate::typing::AnsiMapping;
use crate::{Edit, KeyEvent, OutputMode, State};

/// The engine: all language behaviour lives here, no OS behaviour does.
///
/// Implementations must stay deterministic and side-effect free with respect to
/// the host: no I/O, no logging, no blocking, no thread spawning. A shell calls
/// [`key`](Engine::key) inside a host callback and cannot wait for anything.
pub trait Engine {
    /// Handles one key event and returns the replacement the shell must apply.
    ///
    /// A [`Phase::Test`](crate::Phase::Test) event must not change state.
    fn key(&mut self, event: KeyEvent) -> Edit;

    /// Forgets the current word: focus loss, composition cancel, host-side
    /// deletion detected by the shell.
    fn reset(&mut self);

    /// Switches the active layout.
    fn set_layout(&mut self, layout: LayoutId) -> Result<(), LayoutError>;

    /// Switches the output encoding.
    fn set_mode(&mut self, mode: OutputMode);

    /// Switches the ANSI mapping: the built-in table, or one of the shipped
    /// `Ansi V1` … `Ansi V7` files (R-D21). A mode that is not ANSI ignores it
    /// until it becomes the active mode.
    fn set_ansi_mapping(&mut self, mapping: AnsiMapping);
}

/// Phase 0 implementation: tracks layout, mode and state, produces no edits.
///
/// It exists so the shells, the corpus runner and the FFI surface can be built
/// and exercised before any behaviour is ported. `docs/PARITY.md` lists what
/// each work package has to make it do.
#[derive(Debug, Default)]
pub struct StubEngine {
    state: State,
    mapping: AnsiMapping,
}

impl StubEngine {
    /// A fresh engine on the default layout, Unicode output, modern style.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The current state, for tests and for crash reports.
    #[must_use]
    pub fn state(&self) -> &State {
        &self.state
    }
}

impl Engine for StubEngine {
    fn key(&mut self, _event: KeyEvent) -> Edit {
        Edit::noop()
    }

    fn reset(&mut self) {
        self.state.reset();
    }

    fn set_layout(&mut self, layout: LayoutId) -> Result<(), LayoutError> {
        self.state.layout = layout;
        Ok(())
    }

    fn set_mode(&mut self, mode: OutputMode) {
        self.state.mode = mode;
    }

    fn set_ansi_mapping(&mut self, mapping: AnsiMapping) {
        self.mapping = mapping;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_produces_no_edits() {
        let mut engine = StubEngine::new();
        assert_eq!(engine.key(KeyEvent::text('k')), Edit::noop());
        assert_eq!(
            engine.key(KeyEvent::key(0x08, crate::Phase::Down)),
            Edit::noop()
        );
    }

    #[test]
    fn layout_and_mode_are_recorded() {
        let mut engine = StubEngine::new();
        engine
            .set_layout(LayoutId::from("avro-jatiyo"))
            .expect("the stub accepts every layout");
        engine.set_mode(OutputMode::Ansi);

        assert_eq!(engine.state().layout.as_str(), "avro-jatiyo");
        assert_eq!(engine.state().mode, OutputMode::Ansi);
    }

    #[test]
    fn reset_leaves_the_engine_on_the_default_layout() {
        let mut engine = StubEngine::new();
        engine.set_mode(OutputMode::Ansi);
        engine.reset();

        assert_eq!(engine.state().mode, OutputMode::Ansi);
        assert!(engine.state().word.is_empty());
    }
}
