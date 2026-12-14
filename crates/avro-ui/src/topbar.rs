//! The floating Top Bar window (`docs/DECISIONS.md` R-D46).
//!
//! This module is the Slint half: it owns the generated `AvroTopBar` window and
//! translates between it and [`crate::topbar_state::TopBarState`], which is
//! where every decision lives. A shell that only wants the state does not need
//! this feature at all.

#![allow(missing_docs)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use slint::{ComponentHandle, PhysicalPosition, SharedString};

use crate::topbar_position::{self, BarPosition};
use crate::topbar_state::{LAYOUTS, TopBarState};

mod generated {
    //! The window Slint generates from `ui/topbar.slint`.
    //!
    //! The module is `allow`ed for missing docs because the properties are the
    //! `.slint` file's, not this crate's: documenting them here would duplicate
    //! the design and could drift from it.
    slint::include_modules!();
}

pub use generated::AvroTopBar;

/// Where the bar's position is written, and what it last wrote.
///
/// `settings.json` is the shell's file, so a write is skipped when nothing
/// moved: dragging the bar back to where it was should not touch the file.
struct PositionStore {
    path: Option<std::path::PathBuf>,
    saved: Cell<Option<BarPosition>>,
}

impl PositionStore {
    /// Finds the settings file and the position already in it.
    fn new() -> Self {
        let path = topbar_position::settings_path();
        let saved = path.as_deref().and_then(topbar_position::load);
        Self {
            path,
            saved: Cell::new(saved),
        }
    }

    /// The position read from the file, if there was one.
    fn saved(&self) -> Option<BarPosition> {
        self.saved.get()
    }

    /// Writes `position` unless it is the one already stored.
    ///
    /// A read-only profile must not stop the bar from moving, so a failed write
    /// is ignored: the position is simply not remembered.
    fn save(&self, position: BarPosition) {
        if self.saved.get() == Some(position) {
            return;
        }
        let Some(path) = self.path.as_deref() else {
            return;
        };
        if topbar_position::save(path, position).is_ok() {
            self.saved.set(Some(position));
        }
    }
}

/// One drag in progress: where the pointer grabbed the bar, in physical
/// pixels, and where the window was at that moment.
#[derive(Clone, Copy)]
struct Drag {
    grab_x: f32,
    grab_y: f32,
    left: f32,
    top: f32,
}

/// The bar's window and the state it shows.
pub struct AvroTopBarController {
    ui: AvroTopBar,
    state: Rc<RefCell<TopBarState>>,
}

impl AvroTopBarController {
    /// Creates the window and wires the parts of it that need no session: the
    /// drag handle, the menus and the exit button.
    ///
    /// # Errors
    ///
    /// [`slint::PlatformError`] when no window backend is available, which is
    /// what a headless machine answers.
    pub fn new() -> Result<Self, slint::PlatformError> {
        let ui = AvroTopBar::new()?;
        let state = Rc::new(RefCell::new(TopBarState::new()));

        // The bar opens where the user left it. A profile with no settings, or
        // a settings file with no position in it, leaves the window wherever
        // the system puts it.
        let positions = Rc::new(PositionStore::new());
        if let Some(position) = positions.saved() {
            ui.window()
                .set_position(PhysicalPosition::new(position.x, position.y.max(0)));
        }

        // A drag keeps two physical-pixel values: where inside the window the
        // pointer grabbed it, and where the window is right now. The window
        // position is tracked here instead of being read back from the backend
        // on every move, because a backend can report the position of the move
        // before. The math is absolute, so the bar stays under the pointer and
        // does not drift.
        let drag: Rc<Cell<Option<Drag>>> = Rc::new(Cell::new(None));

        let weak = ui.as_weak();
        let start_drag = Rc::clone(&drag);
        ui.on_drag_start(move |x, y| {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let window = win.window();
            let scale = window.scale_factor();
            let position = window.position();
            start_drag.set(Some(Drag {
                grab_x: x * scale,
                grab_y: y * scale,
                left: position.x as f32,
                top: position.y as f32,
            }));
        });

        let weak = ui.as_weak();
        let move_drag = Rc::clone(&drag);
        ui.on_drag_move(move |x, y| {
            let (Some(drag), Some(win)) = (move_drag.get(), weak.upgrade()) else {
                return;
            };
            let window = win.window();
            let scale = window.scale_factor();
            // The pointer's screen position, from the window it is over now.
            let cursor_x = drag.left + x * scale;
            let cursor_y = drag.top + y * scale;
            let new_left = (cursor_x - drag.grab_x).round();
            // The original clamps the bar to the top edge of the screen.
            let new_top = (cursor_y - drag.grab_y).round().max(0.0);
            window.set_position(PhysicalPosition::new(new_left as i32, new_top as i32));
            move_drag.set(Some(Drag {
                left: new_left,
                top: new_top,
                ..drag
            }));
        });

        // A finished drag is the only moment the position changes, so it is
        // where the bar writes it back. The same position twice writes nothing.
        let end_drag = Rc::clone(&drag);
        let store = Rc::clone(&positions);
        let weak = ui.as_weak();
        ui.on_drag_end(move || {
            end_drag.set(None);
            let Some(win) = weak.upgrade() else {
                return;
            };
            let position = win.window().position();
            store.save(BarPosition {
                x: position.x,
                y: position.y,
            });
        });

        // "Jump to top" keeps the bar's column and puts it on the top edge, the
        // same command the original's main menu offers.
        let store = Rc::clone(&positions);
        let weak = ui.as_weak();
        ui.on_jump_to_top(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let window = win.window();
            let x = window.position().x;
            window.set_position(PhysicalPosition::new(x, 0));
            store.save(BarPosition { x, y: 0 });
        });

        ui.on_exit_requested(|| {
            let _ = slint::quit_event_loop();
        });

        let controller = Self { ui, state };
        controller.push_state();
        Ok(controller)
    }

    /// The window, so a shell can position it or close it.
    #[must_use]
    pub fn window(&self) -> &AvroTopBar {
        &self.ui
    }

    /// The state the bar is showing.
    #[must_use]
    pub fn state(&self) -> TopBarState {
        self.state.borrow().clone()
    }

    /// Replaces the state wholesale and repaints, which is what a shell does
    /// after it has read its session.
    pub fn set_state(&self, state: TopBarState) {
        *self.state.borrow_mut() = state;
        self.push_state();
    }

    /// Copies the state into the Slint properties.
    fn push_state(&self) {
        let state = self.state.borrow().clone();
        self.ui.set_is_bangla(state.is_bangla);
        self.ui
            .set_active_layout(SharedString::from(state.active_layout.as_str()));
        self.ui.set_output_unicode(state.output_unicode);
        self.ui.set_ignore_capslock(state.ignore_capslock);
    }

    /// Wires the four settings the bar can change.
    ///
    /// Each callback both updates the state and tells the shell, so the caller
    /// can push the change into its `avro_core::Session` with
    /// [`TopBarState::apply_all`](crate::topbar_state::TopBarState::apply_all)
    /// (or one of the narrower `apply_*` hooks).
    pub fn bind_session_callbacks<FMode, FLayout, FOutput, FCaps>(
        &self,
        on_mode_toggle: FMode,
        on_layout_select: FLayout,
        on_output_change: FOutput,
        on_caps_change: FCaps,
    ) where
        FMode: Fn(bool) + 'static,
        FLayout: Fn(String) + 'static,
        FOutput: Fn(bool) + 'static,
        FCaps: Fn(bool) + 'static,
    {
        let state = Rc::clone(&self.state);
        self.ui.on_mode_toggled(move |is_bangla| {
            state.borrow_mut().is_bangla = is_bangla;
            on_mode_toggle(is_bangla);
        });

        let state = Rc::clone(&self.state);
        self.ui.on_layout_selected(move |label| {
            state.borrow_mut().select_layout(label.as_str());
            on_layout_select(label.to_string());
        });

        let state = Rc::clone(&self.state);
        self.ui.on_output_mode_changed(move |unicode| {
            state.borrow_mut().set_output_unicode(unicode);
            on_output_change(unicode);
        });

        let state = Rc::clone(&self.state);
        self.ui.on_ignore_capslock_changed(move |ignore| {
            state.borrow_mut().set_ignore_capslock(ignore);
            on_caps_change(ignore);
        });
    }

    /// Wires the buttons that only tell the shell to do something.
    pub fn bind_launchers<FViewer, FMouse, FWeb, FHelp, FLocate>(
        &self,
        on_viewer: FViewer,
        on_mouse: FMouse,
        on_web: FWeb,
        on_help: FHelp,
        on_locate_layout: FLocate,
    ) where
        FViewer: Fn() + 'static,
        FMouse: Fn() + 'static,
        FWeb: Fn() + 'static,
        FHelp: Fn() + 'static,
        FLocate: Fn() + 'static,
    {
        self.ui.on_open_layout_viewer(on_viewer);
        self.ui.on_open_avro_mouse(on_mouse);
        self.ui.on_open_web(on_web);
        self.ui.on_open_help(on_help);
        self.ui.on_locate_layout(on_locate_layout);
    }

    /// Wires the menu entries that have no engine behind them yet.
    ///
    /// The original's menus name tools this shell has not built, so the bar
    /// hands the entry's label to the caller instead of pretending.
    pub fn bind_menu_commands<F>(&self, on_command: F)
    where
        F: Fn(String) + 'static,
    {
        self.ui
            .on_menu_command(move |label| on_command(label.to_string()));
    }

    /// Wires the two "Jump to system tray" entries.
    pub fn bind_tray<F>(&self, on_tray: F)
    where
        F: Fn() + 'static,
    {
        self.ui.on_tray_requested(on_tray);
    }

    /// Shows or hides the Bengali mode in the bar.
    pub fn set_bangla_mode(&self, is_bangla: bool) {
        self.state.borrow_mut().is_bangla = is_bangla;
        self.ui.set_is_bangla(is_bangla);
    }

    /// Runs the bar's event loop until the window closes.
    ///
    /// # Errors
    ///
    /// [`slint::PlatformError`] when the backend cannot run.
    pub fn run(&self) -> Result<(), slint::PlatformError> {
        self.ui.run()
    }
}

/// The menu labels the layout dropdown offers, in order.
#[must_use]
pub fn layout_labels() -> Vec<String> {
    LAYOUTS.iter().map(|entry| entry.label.to_owned()).collect()
}
