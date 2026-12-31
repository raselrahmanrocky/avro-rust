//! The floating Top Bar window.
//!
//! The bar is drawn entirely by `ui/topbar.slint` from the compiled-in SVG
//! artwork in `ui/images/Default`. There is no skin file, bitmap, or legacy
//! coordinate table: the window is the modern Slint implementation, and the
//! controller only moves it, feeds it state, and handles its menus.
//!
//! Two rules shape the controller:
//!
//! * **The Slint file owns the artwork and geometry.** The bar is 285×30 with
//!   nine controls; moving a control is a change to the `.slint` file, not a
//!   lookup in a file on disk.
//! * **Everything the user changes is state, not pixels.** Hover, press, menus,
//!   the mode toggle and the fade are reported to this module and pushed back
//!   as Slint properties.
//!
//! A shell that only wants the candidate card never links this module: it is
//! behind the `topbar` feature (R-D46).

#![allow(missing_docs)]

use crate::locale_sync::LocaleFollower;
use crate::topbar_cursor;
use crate::topbar_hint::{HINT_HIDE_PAUSE_MS, HINT_PAUSE_MS, HintWindow};
use crate::topbar_position::{self, BarPosition, TopBarSettings};
use crate::topbar_state::TopBarState;
use crate::window_mode::{
    ForegroundHook, WindowKeyboardState, WindowModes, apply_state_to_bar, state_from_bar,
};
use avro_ipc::{IpcMessage, PipeServer, WindowsProfileKind};
use slint::{ComponentHandle, PhysicalPosition, SharedString};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

mod generated {
    //! The window Slint generates from `ui/topbar.slint`.
    slint::include_modules!();
}

pub use generated::AvroTopBar;

/// The nine ids, in the bar's own order.
const CONTROL_IDS: [&str; 9] = [
    "avro-icon",
    "keyboard-mode",
    "keyboard-layout",
    "layout-viewer",
    "avro-mouse",
    "tools",
    "web",
    "help",
    "exit",
];

/// The built-in bar's logical size, as `ui/topbar.slint` draws it.
const BAR_SIZE: (u32, u32) = (285, 30);

/// The shell's handler for the layout row's context menu.
///
/// One action name and the layout it was invoked on, so it is named here rather
/// than repeated as a nested `Box<dyn Fn(&str, &str)>` inside the controller's
/// field type.
type LayoutCommands = RefCell<Option<Box<dyn Fn(&str, &str)>>>;

/// The shell handler that applies a restored window state to the shared
/// options, persists it for the hook and TSF services, and syncs the Windows
/// input profile.
type WindowRestore = RefCell<Option<Box<dyn Fn(WindowKeyboardState)>>>;

/// The shared mouse-button dispatcher for the nine bar controls.
type ControlDispatch = Rc<dyn Fn(&str, bool)>;

/// Fade state from `uTopBar.TransparencyTimerTimer` (`docs/DECISIONS.md` R-D53).
///
/// The original polls every 10 ms. This implementation keeps the same five
/// second idle fade and 50 ms fade steps, but schedules each wake for when it is
/// needed: a fade step wakes at its due time, an open menu is polled for
/// outside clicks, and an idle visible bar checks activity only a few times a
/// second. While the bar is hidden in the tray nothing is scheduled at all.
#[derive(Debug, Clone, Copy)]
struct Transparency {
    /// The alpha currently shown.
    alpha: u8,
    /// The alpha the fade is moving toward.
    target: u8,
    /// `LastResult` in the original: the bar is in its active state.
    active: bool,
    /// When the bar was last active; the five-second idle fade counts from here.
    enable_time: Option<Instant>,
    /// When the next 50-alpha step is due, if a fade is in progress.
    next_step: Option<Instant>,
    /// The alpha last accepted by Win32, if the window existed yet.
    applied: Option<u8>,
    /// Slint's own row-hover report, used as a fallback off Windows.
    hovered: bool,
    /// Mouse buttons at the previous poll, for outside-click menu dismissal.
    buttons: [bool; 3],
    /// When the bar last saw user activity, for the idle trim cadence.
    idle_since: Option<Instant>,
    /// When the idle working set was last trimmed, for the periodic re-trim.
    last_idle_trim: Option<Instant>,
}

impl Default for Transparency {
    fn default() -> Self {
        Self {
            alpha: 255,
            target: 255,
            active: true,
            enable_time: None,
            next_step: None,
            applied: None,
            hovered: false,
            buttons: [false; 3],
            idle_since: None,
            last_idle_trim: None,
        }
    }
}

/// The original's `TransparencyTimer.Interval` is 10 ms; it is only used while
/// waiting for the native window to accept its first alpha.
const TRANSPARENCY_TICK: Duration = Duration::from_millis(10);
/// The original sleeps 50 ms between `AlphaBlendValue` steps.
const FADE_STEP_INTERVAL: Duration = Duration::from_millis(50);
/// The original fades down only after five idle seconds.
const IDLE_FADE_AFTER: Duration = Duration::from_secs(5);
/// How often an open menu checks for a click outside the bar.
const MENU_POLL_TICK: Duration = Duration::from_millis(20);
/// How often per-window mode memory checks the foreground window.
const PER_WINDOW_TICK: Duration = Duration::from_millis(100);
/// How long a programmatic profile switch ignores intermediate activation echoes.
const PROFILE_SWITCH_SETTLE_MS: u64 = 1200;
/// How often the visible idle bar looks for a foreground/pointer change.
const IDLE_TICK: Duration = Duration::from_millis(250);
/// While the bar is settled idle, page the working set out again this often.
///
/// Periodic UI work (foreground/locale polling, hook watchdog refreshes and
/// TSF pipe activity) faults a few previously-trimmed heap pages back in over
/// time. A one-shot trim therefore drifts upward again after a typing session;
/// re-trimming every two seconds keeps the idle footprint flat.
const IDLE_TRIM_INTERVAL: Duration = Duration::from_secs(2);

/// Asks Windows to page out the idle bar's working set.
///
/// The pages stay in standby memory, so the next interaction faults them back
/// quickly, while an idle bar stops occupying physical RAM.
fn trim_idle_working_set() {
    crate::memory::trim_process_memory_async();
}

/// Whether a periodic idle trim may run right now.
///
/// It must not page out the candidate card while a real typing heartbeat is
/// recent, nor page out a live Avro dialog (Settings, Layout Viewer, splash)
/// while one of our own windows is in the foreground.
fn idle_trim_allowed() -> bool {
    !crate::memory::typing_recently()
        && crate::window_mode::foreground_process_id() != Some(std::process::id())
}

/// The shared pieces the fade scheduler callback needs.
#[derive(Clone)]
struct TransparencyLoop {
    ui_weak: slint::Weak<AvroTopBar>,
    transparency: Rc<Cell<Transparency>>,
    state: Rc<RefCell<TopBarState>>,
    window_modes: Rc<RefCell<WindowModes>>,
    locale_follower: Rc<RefCell<LocaleFollower>>,
    locale_follow: Rc<Cell<bool>>,
    visible: Rc<Cell<bool>>,
    generation: Rc<Cell<u64>>,
    ipc: Rc<IpcBridge>,
    options: Rc<RefCell<crate::settings_file::AvroSettingsState>>,
    window_restore: Rc<WindowRestore>,
}

/// Shared state of the Named Pipe bridge to the TSF text service.
struct IpcBridge {
    server: RefCell<Option<PipeServer>>,
    timer: RefCell<Option<slint::Timer>>,
    seq: Cell<u64>,
    applying_remote: Cell<bool>,
    last_profile: Cell<Option<WindowsProfileKind>>,
    pending_profile: Cell<Option<(WindowsProfileKind, Instant)>>,
}

impl IpcBridge {
    fn next_seq(&self) -> u64 {
        let seq = self.seq.get().saturating_add(1);
        self.seq.set(seq);
        seq
    }
}

impl Default for IpcBridge {
    fn default() -> Self {
        Self {
            server: RefCell::new(None),
            timer: RefCell::new(None),
            seq: Cell::new(0),
            applying_remote: Cell::new(false),
            last_profile: Cell::new(None),
            pending_profile: Cell::new(None),
        }
    }
}

/// Sends the bar's current engine state to every connected TSF process.
fn broadcast_topbar_state(state: &Rc<RefCell<TopBarState>>, ipc: &Rc<IpcBridge>) {
    if ipc.applying_remote.get() {
        return;
    }
    let server = ipc.server.borrow();
    let Some(server) = server.as_ref() else {
        return;
    };
    let (output_mode, keyboard_layout, target_profile) = {
        let state = state.borrow();
        let output_mode = state.engine_output_mode();
        let keyboard_layout = state.engine_keyboard_layout();
        (
            output_mode,
            keyboard_layout,
            avro_ipc::resolve_target_profile(output_mode, keyboard_layout),
        )
    };
    let seq_id = ipc.next_seq();
    let _ = server.broadcast(&IpcMessage::SetEngineStateFromUi {
        seq_id,
        output_mode,
        keyboard_layout,
        target_profile,
    });
}

/// When the next fade/activity tick is due.
fn next_transparency_delay(
    ui: &AvroTopBar,
    transparency: &Cell<Transparency>,
    window_modes: &Rc<RefCell<WindowModes>>,
) -> Duration {
    if ui.get_open_menu() != 0 || ui.get_context_open() {
        return MENU_POLL_TICK;
    }
    let state = transparency.get();
    if let Some(due) = state.next_step {
        let remaining = due.saturating_duration_since(Instant::now());
        return remaining.max(Duration::from_millis(1));
    }
    if state.applied != Some(state.alpha) {
        return TRANSPARENCY_TICK;
    }
    if window_modes.borrow().is_per_window() {
        return PER_WINDOW_TICK;
    }
    IDLE_TICK
}

/// Rearms the loop after a Slint event woke the bar, replacing older ticks.
fn rearm_transparency_loop(ui: &AvroTopBar, parts: &TransparencyLoop) {
    if !parts.visible.get() {
        return;
    }
    let token = parts.generation.get().wrapping_add(1);
    parts.generation.set(token);
    let delay = next_transparency_delay(ui, &parts.transparency, &parts.window_modes);
    schedule_transparency_tick(parts.clone(), token, delay);
}

/// Schedules one tick of the fade loop, replacing any older generation.
fn schedule_transparency_tick(parts: TransparencyLoop, token: u64, delay: Duration) {
    slint::Timer::single_shot(delay, move || {
        if !parts.visible.get() || parts.generation.get() != token {
            return;
        }
        let Some(ui) = parts.ui_weak.upgrade() else {
            return;
        };
        let now = Instant::now();
        tick_transparency(&ui, &parts.transparency, now);
        sync_window_mode(
            &ui,
            &parts.state,
            &parts.window_modes,
            &parts.options,
            &parts.ipc,
            &parts.window_restore,
        );
        sync_locale_from_windows(
            &ui,
            &parts.state,
            &parts.window_modes,
            &parts.options,
            &parts.locale_follower,
            parts.locale_follow.get(),
            &parts.ipc,
        );
        if !parts.visible.get() || parts.generation.get() != token {
            return;
        }
        let delay = next_transparency_delay(&ui, &parts.transparency, &parts.window_modes);
        schedule_transparency_tick(parts, token, delay);
    });
}

/// One timer tick of the original's `TransparencyTimerTimer`.
fn tick_transparency(ui: &AvroTopBar, transparency: &Cell<Transparency>, now: Instant) {
    let mut state = transparency.get();
    let fade = ui.get_semi_transparent();
    let level = u8::try_from(ui.get_transparency_level().clamp(0, 255)).unwrap_or(80);
    crate::window_mode::observe_foreground();
    let presence = crate::topbar_transparency::presence();
    let hooked_click = crate::topbar_transparency::take_click();
    let buttons = crate::topbar_transparency::mouse_buttons().unwrap_or([false; 3]);
    let clicked = crate::topbar_transparency::new_button_press(state.buttons, buttons);
    state.buttons = buttons;
    // A native popup menu closes on a mouse press anywhere outside it. The
    // expanded bar window is the menu, so a press outside its rect dismisses the
    // open menu even when the click goes to another application.
    if ui.get_open_menu() != 0 || ui.get_context_open() {
        let outside = if let Some((x, y)) = hooked_click {
            crate::topbar_transparency::window_contains(x, y).is_some_and(|inside| !inside)
        } else {
            clicked && presence.is_some_and(|p| !p.inside)
        };
        if outside {
            ui.set_open_menu(0);
            ui.set_context_open(false);
        }
    }
    let menu = ui.get_open_menu() != 0 || ui.get_context_open();
    if state.enable_time.is_none() {
        state.enable_time = Some(now);
    }

    let interacting = state.hovered || menu || presence.is_some_and(|p| p.inside || p.foreground);
    let active_now = if !fade { true } else { interacting };
    if interacting {
        state.idle_since = None;
    } else if state.idle_since.is_none() {
        state.idle_since = Some(now);
    }

    if active_now {
        state.enable_time = Some(now);
        if !state.active {
            state.active = true;
            state.target = 255;
            state.next_step = Some(now);
        } else if state.target != 255 {
            state.target = 255;
            state.next_step = Some(now);
        }
    } else if state.active {
        if state
            .enable_time
            .is_some_and(|since| now.duration_since(since) >= IDLE_FADE_AFTER)
        {
            state.active = false;
            state.target = level;
            state.next_step = Some(now);
        }
    } else if state.target != level {
        state.target = level;
        state.next_step = Some(now);
    }

    if state.alpha != state.target {
        if state.next_step.is_none() {
            state.next_step = Some(now);
        }
        if state.next_step.is_some_and(|due| now >= due) {
            state.alpha = crate::topbar_transparency::next_alpha(state.alpha, state.target);
            state.next_step = (state.alpha != state.target).then(|| now + FADE_STEP_INTERVAL);
        }
    } else {
        state.next_step = None;
    }

    if state.applied != Some(state.alpha) && crate::topbar_transparency::apply(state.alpha) {
        state.applied = Some(state.alpha);
    }
    // Keep the idle working set bounded even when the pointer happens to rest
    // over the bar (which counts as "interacting" for the fade), and regardless
    // of the five-second fade. Skip only while a menu is open or a real typing
    // heartbeat arrived just now, so the candidate card is never paged out in
    // the middle of a word.
    let settled_opacity = state.alpha == state.target && state.applied == Some(state.alpha);
    let trim_quiet = !menu && settled_opacity && idle_trim_allowed();
    if trim_quiet
        && state
            .last_idle_trim
            .is_none_or(|last| now.duration_since(last) >= IDLE_TRIM_INTERVAL)
    {
        state.last_idle_trim = Some(now);
        transparency.set(state);
        trim_idle_working_set();
        return;
    }
    transparency.set(state);
}

/// Saves the bar's current mode, output, layout and ANSI encoding for the
/// current foreground window.
fn remember_window_state(
    state: &Rc<RefCell<TopBarState>>,
    options: &Rc<RefCell<crate::settings_file::AvroSettingsState>>,
    modes: &Rc<RefCell<WindowModes>>,
) {
    let snapshot = {
        let state = state.borrow();
        let options = options.borrow();
        state_from_bar(&state, &options.ansi_encoding)
    };
    modes.borrow_mut().remember_current(snapshot);
}

/// Copies a [`TopBarState`] into the Slint properties after a window restore.
fn push_state_to_ui(ui: &AvroTopBar, state: &TopBarState) {
    ui.set_is_bangla(state.is_bangla);
    ui.set_active_layout(SharedString::from(state.active_layout.as_str()));
    ui.set_output_unicode(state.output_unicode);
    ui.set_ignore_capslock(state.ignore_capslock);
}

/// Applies the per-window state when "Keyboard Mode Switching" is set to
/// "Per Application Window".
///
/// The previous foreground window's full state is saved, then the new window's
/// saved state (or the inherited shared state for a first-seen window) is
/// applied to the bar and engine state. The shell's restore handler persists
/// the layout/encoding for the hook and TSF sessions and syncs the Windows
/// language bar.
fn sync_window_mode(
    ui: &AvroTopBar,
    state: &Rc<RefCell<TopBarState>>,
    modes: &Rc<RefCell<WindowModes>>,
    options: &Rc<RefCell<crate::settings_file::AvroSettingsState>>,
    ipc: &Rc<IpcBridge>,
    restore: &Rc<WindowRestore>,
) {
    if !modes.borrow().is_per_window() {
        return;
    }
    modes.borrow_mut().prune_destroyed();
    let foreground = crate::window_mode::foreground_app_window();
    let current = {
        let state = state.borrow();
        let options = options.borrow();
        state_from_bar(&state, &options.ansi_encoding)
    };
    let Some(wanted) = modes.borrow_mut().sync(foreground, current.clone()) else {
        return;
    };
    if wanted != current {
        let bar_changed = {
            let mut bar_state = state.borrow_mut();
            apply_state_to_bar(&wanted, &mut bar_state)
        };
        let output_changed = current.output_mode != wanted.output_mode;
        let encoding_changed = current.ansi_encoding != wanted.ansi_encoding;
        if encoding_changed && !wanted.ansi_encoding.is_empty() {
            let labels = crate::settings_file::ansi_encoding_menu_labels();
            if let Some(index) = labels
                .iter()
                .position(|label| label.eq_ignore_ascii_case(&wanted.ansi_encoding))
            {
                ui.set_ansi_encoding(i32::try_from(index).unwrap_or(0));
            }
        }
        {
            let mut options = options.borrow_mut();
            if output_changed {
                options.output_as_ansi = wanted.output_mode == avro_core::OutputMode::Ansi;
            }
            if encoding_changed && !wanted.ansi_encoding.is_empty() {
                options.ansi_encoding.clone_from(&wanted.ansi_encoding);
            }
        }
        if bar_changed {
            let snapshot = state.borrow().clone();
            push_state_to_ui(ui, &snapshot);
            avro_ipc::publish_keyboard_mode(snapshot.is_bangla);
        }
        broadcast_topbar_state(state, ipc);
    }
    // Even when two windows share the same logical state, a focus switch
    // re-syncs the Windows input profile and TSF language bar for the new
    // foreground window.
    if let Some(handler) = restore.borrow().as_ref() {
        handler(wanted);
    }
}

/// Follows a language change made in Windows (Win+Space or the taskbar flyout)
/// back into the Top Bar.
fn sync_locale_from_windows(
    ui: &AvroTopBar,
    state: &Rc<RefCell<TopBarState>>,
    modes: &Rc<RefCell<WindowModes>>,
    options: &Rc<RefCell<crate::settings_file::AvroSettingsState>>,
    follower: &Rc<RefCell<LocaleFollower>>,
    enabled: bool,
    ipc: &Rc<IpcBridge>,
) {
    let current_mode = ui.get_is_bangla();
    let now = Instant::now();
    // An app running the TSF service reports profile changes over IPC; its
    // substitute layout would make keyboard-layout polling disagree.
    let tsf_owns_foreground = crate::window_mode::foreground_process_id().is_some_and(|pid| {
        ipc.server
            .borrow()
            .as_ref()
            .is_some_and(|server| server.client_pids().contains(&pid))
    });
    if !enabled || tsf_owns_foreground {
        // Clear any pending candidate while the option is off.
        let _ = follower.borrow_mut().observe(None, current_mode, now);
        return;
    }
    let observed = crate::locale_sync::active_windows_bangla();
    let Some(wanted) = follower.borrow_mut().observe(observed, current_mode, now) else {
        return;
    };
    if wanted == current_mode {
        return;
    }
    let foreground = crate::window_mode::foreground_app_window();
    let mut snapshot = {
        let state = state.borrow();
        let options = options.borrow();
        state_from_bar(&state, &options.ansi_encoding)
    };
    snapshot.mode = if wanted {
        avro_core::dispatch::KeyboardMode::Bangla
    } else {
        avro_core::dispatch::KeyboardMode::SysDefault
    };
    if foreground != 0 {
        modes.borrow_mut().remember(foreground, snapshot);
    } else {
        modes.borrow_mut().remember_current(snapshot);
    }
    ui.set_is_bangla(wanted);
    state.borrow_mut().is_bangla = wanted;
    ui.invoke_mode_toggled(wanted);
}

/// How many times the fade retries while the native window is still being made.
///
/// A window is not created until the platform maps it, and a slow first frame can
/// postpone that past any single delay; 20 tries at 200 ms is four seconds, which
/// is far longer than a first frame takes and still bounded.
const ALPHA_TRIES: u8 = 20;

/// The tooltip a control shows while the pointer is over it.
///
/// Every sentence and line break is the original's own, from
/// `uTopBar.InitHints` in `uTopBar.pas`:
///
/// * the emblem has two lines, `Drag to move TopBar.` and `Click for menu.`;
/// * the mode button names the configured `ModeSwitchKey` on its second line;
/// * the rest are the captions the original gives its eight controls, including
///   the web button's `Check for update or visit OmicronLab` and the exit
///   button's `Minimize or exit Avro Keyboard`.
///
/// Lines are separated by a bare carriage return, which is what Delphi's `#13`
/// is and what `DrawText` breaks on.
#[must_use]
pub fn hint_for(id: &str, mode_switch_key: &str) -> String {
    match id {
        "avro-icon" => String::from("Drag to move TopBar.\rClick for menu."),
        "keyboard-mode" => {
            if mode_switch_key.is_empty() || mode_switch_key == "None" {
                String::from("Click to start typing Bangla")
            } else {
                format!("Click to start typing Bangla\ror Press {mode_switch_key}.")
            }
        }
        "keyboard-layout" => String::from("Select your Bangla keyboard layout."),
        "layout-viewer" => String::from("View current keyboard layout with Layout Viewer."),
        "avro-mouse" => {
            String::from("Click and type Bangla with Avro Mouse (onscreen Bangla keyboard).")
        }
        "tools" => String::from("Tools and settings."),
        "web" => String::from("Check for update or visit OmicronLab"),
        "help" => String::from("Help menu"),
        _ => String::from("Minimize or exit Avro Keyboard"),
    }
}

/// The hover hint: one control's popup, armed for 500 ms and shown 2,500 ms.
///
/// `TTopBar` has one `THintWindow` and one timer pair: `MouseEnter` arms the
/// show timer (`Application.HintPause`, 500 ms), `MouseLeave` or `MouseDown`
/// cancels it, and once shown the hint stays for `Application.HintHidePause`
/// (2,500 ms) unless one of those events takes it down first. While a popup menu
/// is open no hint is armed or shown: the original never shows a hint and a
/// menu together. `single_shot` timers cannot be stopped, so a generation number
/// makes a cancelled timer's callback a no-op.
struct HintState {
    window: RefCell<HintWindow>,
    generation: Cell<u64>,
    visible: Cell<bool>,
    menu_open: Cell<bool>,
}

impl HintState {
    fn new() -> Self {
        Self {
            window: RefCell::new(HintWindow::new()),
            generation: Cell::new(0),
            visible: Cell::new(false),
            menu_open: Cell::new(false),
        }
    }

    /// Whether a menu is open and therefore suppressing hints right now.
    fn menu_open(&self) -> bool {
        self.menu_open.get()
    }

    /// Records that a menu opened or closed; opening one takes a hint down.
    fn set_menu_open(&self, open: bool) {
        self.menu_open.set(open);
        if open {
            self.cancel();
        }
    }

    /// Arms the hint for `text` after the VCL hint pause.
    fn arm(self: &Rc<Self>, text: String, drag_cursor: bool) {
        self.cancel();
        if self.menu_open.get() {
            return;
        }
        let token = self.generation.get();
        let weak = Rc::downgrade(self);
        slint::Timer::single_shot(Duration::from_millis(HINT_PAUSE_MS), move || {
            let Some(hint) = weak.upgrade() else {
                return;
            };
            if hint.generation.get() != token || hint.menu_open.get() {
                return;
            }
            hint.window.borrow().show(&text, drag_cursor);
            hint.visible.set(true);
            let weak = Rc::downgrade(&hint);
            slint::Timer::single_shot(Duration::from_millis(HINT_HIDE_PAUSE_MS), move || {
                if let Some(hint) = weak.upgrade() {
                    if hint.generation.get() == token {
                        hint.cancel();
                    }
                }
            });
        });
    }

    /// Cancels an armed hint and hides a visible one.
    fn cancel(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        if self.visible.replace(false) {
            self.window.borrow().hide();
        }
    }
}

/// Installs the emblem's multi-drag cursor, retrying while the native window
/// is still being created (it does not exist until the backend maps it).
fn install_cursor_until_ready(tries: u8) {
    if topbar_cursor::install() {
        return;
    }
    if tries == 0 {
        return;
    }
    slint::Timer::single_shot(Duration::from_millis(200), move || {
        install_cursor_until_ready(tries - 1);
    });
}

/// Where the bar's position is written, and what it last wrote.
///
/// The whole record is kept, not just the position: the settings file also holds
/// the dialog's options and the card's theme, and the merge in
/// [`topbar_position::save`] is what keeps them.
struct PositionStore {
    path: Option<std::path::PathBuf>,
    saved: RefCell<TopBarSettings>,
}

impl PositionStore {
    fn new() -> Self {
        // `settings_file` and not `settings_path`: it honours `AVRO_SETTINGS`,
        // which exists so a harness — or a run against a scratch profile — never
        // writes the real one.
        Self::at(settings_file())
    }

    /// The store for a settings file, or for none.
    ///
    /// The path is a parameter so a test never reads or writes the real profile.
    fn at(path: Option<std::path::PathBuf>) -> Self {
        let saved = path
            .as_deref()
            .map_or_else(Default::default, topbar_position::load);
        Self {
            path,
            saved: RefCell::new(saved),
        }
    }

    fn settings(&self) -> TopBarSettings {
        self.saved.borrow().clone()
    }

    /// Records the position, unless it is the one already stored.
    ///
    /// A read-only profile must not stop the bar from moving, so a failed write
    /// is ignored: the position is simply not remembered.
    fn save_position(&self, position: BarPosition) {
        if self.saved.borrow().position == Some(position) {
            return;
        }
        self.saved.borrow_mut().position = Some(position);
        let _ = self.write();
    }

    /// Writes the whole record, merging with the file.
    fn write(&self) -> Result<(), String> {
        let Some(path) = self.path.as_deref() else {
            // No profile folder is not a failure: the bar simply remembers
            // nothing between runs.
            return Ok(());
        };
        let settings = self.saved.borrow().clone();
        topbar_position::save(path, &settings).map_err(|error| error.to_string())
    }
}

/// One drag in progress: where the pointer grabbed the emblem, in physical
/// pixels relative to the window, and whether it has moved like VCL's
/// `FDragMoved`.
#[derive(Clone, Copy)]
struct Drag {
    grab_x: f32,
    grab_y: f32,
    moved: bool,
}

/// The original's popup anchor for a control in the bar's top row:
/// `(Left + control.Left, Top + control.Top + control.Height)`, which is the
/// bar's bottom edge at the control's left edge for every runtime skin button.
fn control_anchor(ui: &AvroTopBar, control_x: f32) -> (i32, i32) {
    let window = ui.window();
    let scale = window.scale_factor();
    let position = window.position();
    let x = (control_x * scale).round() as i32;
    let y = (BAR_SIZE.1 as f32 * scale).round() as i32;
    (position.x + x, position.y + y)
}

/// Hides the bar's hover/press plates, lets Slint paint that clean state, then
/// runs a blocking native menu.
///
/// `TrackPopupMenuEx` runs a nested message loop. Starting it from inside a
/// pointer callback leaves Slint's touch capture and drag state live while the
/// menu pumps messages, so a click on the bar's next control gets treated as a
/// drag of the previous one. Deferring the menu to the next event-loop turn
/// lets Slint finish the pointer event first.
fn defer_native_menu(ui: &AvroTopBar, work: impl FnOnce(&AvroTopBar) + 'static) {
    ui.set_native_menu_open(true);
    ui.window().request_redraw();
    let weak = ui.as_weak();
    // One frame is enough for the released control to repaint before
    // `TrackPopupMenuEx` blocks Slint's event loop.
    slint::Timer::single_shot(Duration::from_millis(16), move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        work(&ui);
    });
}

/// Restores the bar's normal control rendering after a native menu closes.
fn finish_native_menu(ui: &AvroTopBar) {
    ui.set_native_menu_open(false);
    ui.window().request_redraw();
    crate::topbar_transparency::refresh_pointer();
    crate::topbar_transparency::raise_bar();
    // Other topmost windows can reassert themselves shortly after a
    // foreground handoff, so re-check the bar after that reaction settles.
    slint::Timer::single_shot(Duration::from_millis(160), || {
        crate::topbar_transparency::raise_bar();
    });
}

/// The bar control under a point in the bar's logical coordinates.
fn control_id_at_logical(x: f32, y: f32) -> Option<&'static str> {
    if !(0.0..BAR_SIZE.1 as f32).contains(&y) {
        return None;
    }
    if (3.0..33.0).contains(&x) {
        return Some("avro-icon");
    }
    if (35.0..90.0).contains(&x) {
        return Some(if y < 22.0 {
            "keyboard-mode"
        } else {
            "keyboard-layout"
        });
    }
    if (92.0..122.0).contains(&x) {
        return Some("layout-viewer");
    }
    if (124.0..154.0).contains(&x) {
        return Some("avro-mouse");
    }
    if (156.0..186.0).contains(&x) {
        return Some("tools");
    }
    if (188.0..218.0).contains(&x) {
        return Some("web");
    }
    if (220.0..250.0).contains(&x) {
        return Some("help");
    }
    if (252.0..282.0).contains(&x) {
        return Some("exit");
    }
    None
}

/// Runs the normal control action for `id` through the generated callbacks.
fn invoke_control_action(ui: &AvroTopBar, id: &str, left: bool) {
    if id == "avro-icon" || !left {
        ui.invoke_control_right_clicked(SharedString::from(id));
    } else {
        ui.invoke_control_clicked(SharedString::from(id));
    }
}

/// Arms the mouse hook and discards the click that opened a native popup.
fn begin_native_menu() {
    let _ = crate::topbar_transparency::mouse_buttons();
    let _ = crate::topbar_transparency::take_click_info();
}

/// Clears the mouse-hook drag handoff after a native popup was dismissed to
/// start a native bar drag. The hook already re-enabled the bar.
fn take_native_drag_handoff() -> bool {
    if !crate::topbar_transparency::take_drag_handoff() {
        return false;
    }
    let _ = crate::topbar_transparency::take_click_info();
    crate::topbar_transparency::set_bar_enabled(true);
    crate::topbar_transparency::refresh_pointer();
    true
}

/// Runs work once the mouse button that triggered it has been released.
fn after_buttons_released(work: impl FnOnce() + 'static) {
    fn poll(work: Option<Box<dyn FnOnce()>>) {
        let down = crate::topbar_transparency::mouse_buttons()
            .is_some_and(|buttons| buttons.iter().any(|pressed| *pressed));
        if down {
            slint::Timer::single_shot(Duration::from_millis(5), move || poll(work));
        } else if let Some(work) = work {
            work();
        }
    }
    poll(Some(Box::new(work)));
}

/// Opens the emblem's main menu at its original anchor.
fn show_main_menu(ui: &AvroTopBar, tools_menu: Option<&Rc<crate::tools_menu::ToolsMenuHost>>) {
    let host = tools_menu.cloned();
    defer_native_menu(ui, move |ui| {
        ui.set_context_open(false);
        ui.set_open_menu(0);
        let Some(host) = host else {
            finish_native_menu(ui);
            return;
        };
        let labels = [
            ("Toggle keyboard mode", Some("toggle-mode.ico")),
            ("Jump to top", Some("jump-top.ico")),
            ("Jump to system tray", Some("jump-tray.ico")),
        ];
        let (x, y) = control_anchor(ui, 3.0);
        begin_native_menu();
        let choice = crate::native_menu::show_simple_menu(host.hwnd(), x, y, &labels);
        let drag_handoff = take_native_drag_handoff();
        finish_native_menu(ui);
        if drag_handoff {
            return;
        }
        if let Some(index) = choice {
            match index {
                0 => {
                    let now = !ui.get_is_bangla();
                    ui.set_is_bangla(now);
                    ui.invoke_mode_toggled(now);
                }
                1 => ui.invoke_jump_to_top(),
                2 => ui.invoke_tray_requested(),
                _ => {}
            }
        }
    });
}

/// Toggles the Slint layout menu at the anchor of the control that opened it.
/// `x` is the control's runtime left edge: 35 for the chevron, 92 for the
/// layout viewer's non-left click.
fn toggle_layout_menu(ui: &AvroTopBar, x: f32) {
    let same = ui.get_open_menu() == 3 && (ui.get_layout_menu_x() - x).abs() < 0.5;
    ui.set_context_open(false);
    if same {
        ui.set_open_menu(0);
    } else {
        ui.set_layout_menu_x(x);
        ui.set_open_menu(3);
    }
}

fn show_tools_menu(
    ui: &AvroTopBar,
    host: &Rc<crate::tools_menu::ToolsMenuHost>,
    options: &Rc<RefCell<crate::settings_file::AvroSettingsState>>,
) {
    let host = Rc::clone(host);
    let options = Rc::clone(options);
    defer_native_menu(ui, move |ui| {
        let position = ui.window().position();
        let (x, y) =
            crate::tools_menu::menu_anchor((position.x, position.y), ui.window().scale_factor());
        let opts = options.borrow().clone();
        begin_native_menu();
        let choice = host.show(x, y, &opts);
        let drag_handoff = take_native_drag_handoff();
        finish_native_menu(ui);
        if drag_handoff {
            return;
        }
        if let Some(choice) = choice {
            if let Some(cmd) = crate::tools_menu::ToolsMenuHost::commands_for(&choice) {
                match cmd {
                    crate::tools_menu::ToolsCommand::Menu(label) => {
                        ui.invoke_menu_command(label.into());
                    }
                    crate::tools_menu::ToolsCommand::Context {
                        action,
                        target,
                        kind,
                    } => {
                        ui.invoke_context_command(action.into(), target.into(), kind.into());
                    }
                }
            }
        }
    });
}

fn show_web_menu(ui: &AvroTopBar, host: &Rc<crate::tools_menu::ToolsMenuHost>) {
    let host = Rc::clone(host);
    defer_native_menu(ui, move |ui| {
        let labels = [
            ("Check for Update", Some("context-update.svg")),
            ("-", None),
            ("Resources Management", Some("resources.ico")),
            ("Free Bangla Fonts...", Some("free-fonts.svg")),
            ("www.OmicronLab.com", Some("omicronlab.png")),
            ("-", None),
            ("Avro Community on Telegram", Some("telegram.png")),
            ("Avro Community on Facebook", Some("facebook.png")),
        ];
        let (x, y) = control_anchor(ui, 188.0);
        begin_native_menu();
        let choice = crate::native_menu::show_simple_menu(host.hwnd(), x, y, &labels);
        let drag_handoff = take_native_drag_handoff();
        finish_native_menu(ui);
        if drag_handoff {
            return;
        }
        if let Some(index) = choice
            && labels[index].0 != "-"
        {
            let label = labels[index].0;
            ui.invoke_menu_command(label.into());
        }
    });
}

fn show_help_menu(ui: &AvroTopBar, host: &Rc<crate::tools_menu::ToolsMenuHost>) {
    let host = Rc::clone(host);
    defer_native_menu(ui, move |ui| {
        let labels = [("About Avro Keyboard...", Some("about.png"))];
        let (x, y) = control_anchor(ui, 220.0);
        begin_native_menu();
        let chosen = crate::native_menu::show_simple_menu(host.hwnd(), x, y, &labels);
        let drag_handoff = take_native_drag_handoff();
        finish_native_menu(ui);
        if drag_handoff {
            return;
        }
        if chosen.is_some() {
            ui.set_open_menu(8);
        }
    });
}

fn show_exit_menu(ui: &AvroTopBar, host: &Rc<crate::tools_menu::ToolsMenuHost>) {
    let host = Rc::clone(host);
    defer_native_menu(ui, move |ui| {
        let labels = [
            ("Jump to system tray", Some("jump-tray.ico")),
            ("Exit", Some("exit.svg")),
        ];
        let (x, y) = control_anchor(ui, 252.0);
        begin_native_menu();
        let choice = crate::native_menu::show_simple_menu(host.hwnd(), x, y, &labels);
        let drag_handoff = take_native_drag_handoff();
        finish_native_menu(ui);
        if drag_handoff {
            return;
        }
        if let Some(index) = choice {
            if index == 0 {
                ui.invoke_tray_requested();
            } else {
                ui.invoke_exit_requested();
            }
        }
    });
}

/// The bar's window and the state it shows.
pub struct AvroTopBarController {
    ui: AvroTopBar,
    state: Rc<RefCell<TopBarState>>,
    /// The shell's handler for the layout row context menu.
    ///
    /// It is a cell rather than a plain closure because the callback is wired
    /// when the window is created and the shell binds its handler afterwards,
    /// like every other shell-facing hook on this controller.
    layout_commands: Rc<LayoutCommands>,
    /// The popup hint and its show/hide timers.
    hint: Rc<HintState>,
    /// The mode-switch key the mode button's hint names.
    mode_key: Rc<RefCell<String>>,
    /// The fade state and its adaptive wake schedule.
    transparency: Rc<Cell<Transparency>>,
    transparency_visible: Rc<Cell<bool>>,
    transparency_generation: Rc<Cell<u64>>,
    /// What the X button does: `0` tray, `1` exit, `2` show the exit menu.
    close_button_mode: Rc<Cell<i32>>,
    /// Per-window keyboard state memory for the Global output page's scope.
    window_modes: Rc<RefCell<WindowModes>>,
    /// Shell handler that applies a restored window state to options, saves it
    /// for the hook/TSF sessions and syncs the Windows input profile.
    window_restore: Rc<WindowRestore>,
    /// The out-of-context foreground WinEvent hook; dropping it unhooks.
    _foreground_hook: RefCell<Option<ForegroundHook>>,
    /// Debounces the foreground application's Windows input language and
    /// ignores the settling window after Avro's own switches.
    locale_follower: Rc<RefCell<LocaleFollower>>,
    /// Whether "Automatically change Input Locale/Input Language" is on.
    locale_follow: Rc<Cell<bool>>,
    /// The Named Pipe bridge to the TSF text service.
    ipc: Rc<IpcBridge>,
    /// Repeated timer that keeps the idle working set flat after a typing
    /// session, even when the bar is hidden in the tray.
    idle_trimmer: slint::Timer,
    /// The owner handle and state for the native Tools menu.
    ///
    /// The popup is owned by the live Top Bar window itself; this value only
    /// remembers the last menu state (see `crate::tools_menu`).
    tools_menu: Option<std::rc::Rc<crate::tools_menu::ToolsMenuHost>>,
    /// When a native popup last exited, for the close-click debounce.
    /// The last options pushed into the bar, kept so the native Tools menu can
    /// be built from the same record the Slint menu used.
    options: std::rc::Rc<std::cell::RefCell<crate::settings_file::AvroSettingsState>>,
}

impl AvroTopBarController {
    /// Creates the window and wires the parts that need no session: the drag
    /// handle, the menus and the exit button.
    ///
    /// # Errors
    ///
    /// [`slint::PlatformError`] when no window backend is available, which is
    /// what a headless machine answers.
    pub fn new() -> Result<Self, slint::PlatformError> {
        let ui = AvroTopBar::new()?;
        // Check/radio tiles, submenu arrows and the hot-item colour come from
        // the Windows menu theme engine, not from image files.
        let theme = crate::menu_theme::ThemeAssets::load();
        {
            let style = ui.global::<generated::MenuTheme>();
            style.set_check_tile(theme.check_tile);
            style.set_check_tile_hot(theme.check_tile_hot);
            style.set_radio_tile(theme.radio_tile);
            style.set_radio_tile_hot(theme.radio_tile_hot);
            style.set_arrow(theme.arrow);
            style.set_arrow_hot(theme.arrow_hot);
            style.set_hover_color(theme.hover);
            style.set_gutter_hover_color(theme.gutter_hover);
        }
        let state = Rc::new(RefCell::new(TopBarState::new()));
        let positions = Rc::new(PositionStore::new());
        let settings = positions.settings();
        {
            let scale = ui.window().scale_factor();
            let bar_width = (BAR_SIZE.0 as f32 * scale).round() as i32;
            let screen_width = topbar_position::primary_screen_width();
            let x = topbar_position::startup_x(
                settings.position.map(|position| position.x),
                bar_width,
                screen_width,
            );
            ui.window().set_position(PhysicalPosition::new(x, 0));
        }

        // The mode label is live text in the built-in bar, in the mode button's
        // own rectangle.
        ui.set_mode_x(35.0);
        ui.set_mode_y(0.0);
        ui.set_mode_width(55.0);
        ui.set_mode_height(22.0);
        ui.set_mode_shows_text(true);

        // The layout menu is the built-in phonetic mode first, then every layout
        // file in the layouts folder (or the shipped fallback before seeding).
        let layouts = layout_labels();
        ui.set_layouts(model(strings(&layouts)));
        let (bangla_layouts, other_layouts) = group_layouts(layouts.get(1..).unwrap_or_default());
        ui.set_bangla_layouts(model(strings(&bangla_layouts)));
        ui.set_other_layouts(model(strings(&other_layouts)));

        let controller = Self {
            ui,
            state,
            layout_commands: Rc::new(RefCell::new(None)),
            hint: Rc::new(HintState::new()),
            mode_key: Rc::new(RefCell::new(String::from("F9"))),
            transparency: Rc::new(Cell::new(Transparency::default())),
            transparency_visible: Rc::new(Cell::new(false)),
            transparency_generation: Rc::new(Cell::new(0)),
            close_button_mode: Rc::new(Cell::new(2)),
            window_modes: Rc::new(RefCell::new(WindowModes::default())),
            window_restore: Rc::new(RefCell::new(None)),
            _foreground_hook: RefCell::new(None),
            locale_follower: Rc::new(RefCell::new(LocaleFollower::default())),
            locale_follow: Rc::new(Cell::new(false)),
            ipc: Rc::new(IpcBridge::default()),
            idle_trimmer: slint::Timer::default(),
            tools_menu: crate::tools_menu::ToolsMenuHost::create().map(std::rc::Rc::new),
            options: std::rc::Rc::new(std::cell::RefCell::new(
                crate::settings_file::AvroSettingsState::default(),
            )),
        };
        controller.wire_drag(&positions);
        controller.wire_controls();
        crate::native_menu::start_asset_preload();
        controller.start_transparency();
        controller.start_idle_trimmer();
        controller.install_foreground_watcher();
        // The emblem's crMultiDrag cursor is installed on the native window
        // once the backend has created it.
        install_cursor_until_ready(ALPHA_TRIES);
        controller.push_state();
        Ok(controller)
    }

    /// Starts the fade scheduler, matching the original's `TransparencyTimer`.
    /// It retries the first alpha apply until Slint has mapped the native
    /// window, then wakes only when the fade, a menu or idle activity needs it.
    fn start_transparency(&self) {
        self.refresh_transparency();
        self.resume_transparency();
    }

    /// Starts the one-second idle trimmer.
    ///
    /// The fade loop stops when the bar is hidden in the tray; this timer keeps
    /// running so a typing session followed by tray-minimise still returns to
    /// the low idle footprint. It only queues an asynchronous trim and skips
    /// while the bar is typing, has a menu open, or one of our own dialogs is
    /// in the foreground.
    fn start_idle_trimmer(&self) {
        let weak = self.ui.as_weak();
        let window_modes = Rc::clone(&self.window_modes);
        self.idle_trimmer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || {
                window_modes.borrow_mut().prune_destroyed();
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let menu_open = ui.get_open_menu() != 0 || ui.get_context_open();
                if !menu_open && idle_trim_allowed() {
                    trim_idle_working_set();
                }
            },
        );
    }

    fn loop_parts(&self) -> TransparencyLoop {
        TransparencyLoop {
            ui_weak: self.ui.as_weak(),
            transparency: Rc::clone(&self.transparency),
            state: Rc::clone(&self.state),
            window_modes: Rc::clone(&self.window_modes),
            locale_follower: Rc::clone(&self.locale_follower),
            locale_follow: Rc::clone(&self.locale_follow),
            visible: Rc::clone(&self.transparency_visible),
            generation: Rc::clone(&self.transparency_generation),
            ipc: Rc::clone(&self.ipc),
            options: Rc::clone(&self.options),
            window_restore: Rc::clone(&self.window_restore),
        }
    }

    /// Installs the out-of-context `EVENT_SYSTEM_FOREGROUND` WinEvent hook.
    ///
    /// Focus switches between application windows schedule the same full-state
    /// sync the visible timer runs, so the target window's mode/output/layout
    /// is restored even while the bar is hidden in the tray.
    fn install_foreground_watcher(&self) {
        if self._foreground_hook.borrow().is_some() {
            return;
        }
        let parts = self.loop_parts();
        let hook = crate::window_mode::install_foreground_hook(move |_window| {
            let parts = parts.clone();
            slint::Timer::single_shot(Duration::ZERO, move || {
                let Some(ui) = parts.ui_weak.upgrade() else {
                    return;
                };
                sync_window_mode(
                    &ui,
                    &parts.state,
                    &parts.window_modes,
                    &parts.options,
                    &parts.ipc,
                    &parts.window_restore,
                );
            });
        });
        *self._foreground_hook.borrow_mut() = Some(hook);
    }

    /// Binds the shell handler that applies a restored window state.
    pub fn bind_window_state_restore<F>(&self, handler: F)
    where
        F: Fn(WindowKeyboardState) + 'static,
    {
        *self.window_restore.borrow_mut() = Some(Box::new(handler));
    }

    /// Saves the current bar state for the current foreground target window.
    fn remember_current_state(&self) {
        remember_window_state(&self.state, &self.options, &self.window_modes);
    }

    /// Shows the loop and schedules its next wake.
    fn resume_transparency(&self) {
        self.transparency_visible.set(true);
        let parts = self.loop_parts();
        let token = parts.generation.get().wrapping_add(1);
        parts.generation.set(token);
        let delay = next_transparency_delay(&self.ui, &self.transparency, &self.window_modes);
        schedule_transparency_tick(parts, token, delay);
    }

    /// Stops scheduling ticks while the bar is hidden in the tray.
    fn pause_transparency(&self) {
        self.transparency_visible.set(false);
        let token = self.transparency_generation.get().wrapping_add(1);
        self.transparency_generation.set(token);
    }

    fn rearm_transparency(&self) {
        let parts = self.loop_parts();
        rearm_transparency_loop(&self.ui, &parts);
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

    /// Replaces the state wholesale and repaints.
    pub fn set_state(&self, state: TopBarState) {
        *self.state.borrow_mut() = state;
        self.push_state();
    }

    /// The Windows input profile matching the bar's current mode and layout.
    #[must_use]
    pub fn target_profile(&self) -> WindowsProfileKind {
        self.state.borrow().target_profile()
    }

    /// Whether the bar is currently applying a profile change from Windows.
    #[must_use]
    pub fn is_applying_remote(&self) -> bool {
        self.ipc.applying_remote.get()
    }

    /// Starts the Named Pipe server that synchronises with the TSF service.
    pub fn start_ipc_sync(self: &Rc<Self>) {
        if self.ipc.server.borrow().is_some() {
            return;
        }
        let Ok(server) = PipeServer::start() else {
            return;
        };
        *self.ipc.server.borrow_mut() = Some(server);
        let weak = Rc::downgrade(self);
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(50),
            move || {
                if let Some(controller) = weak.upgrade() {
                    controller.poll_ipc();
                }
            },
        );
        self.ipc.timer.borrow_mut().replace(timer);
        self.broadcast_engine_state();
    }

    /// Broadcasts the bar's current mode, layout and target profile.
    fn broadcast_engine_state(&self) {
        broadcast_topbar_state(&self.state, &self.ipc);
    }

    /// Drains messages received from the TSF service.
    fn poll_ipc(&self) {
        let mut incoming = Vec::new();
        {
            let server = self.ipc.server.borrow();
            let Some(server) = server.as_ref() else {
                return;
            };
            while let Some(message) = server.try_recv() {
                incoming.push(message);
            }
        }
        for message in incoming {
            self.handle_ipc_message(message);
        }
    }

    /// Answers the TSF service with the resolved engine state.
    fn send_ipc_state(
        &self,
        output_mode: avro_ipc::OutputMode,
        keyboard_layout: avro_ipc::KeyboardLayout,
    ) {
        let server = self.ipc.server.borrow();
        if let Some(server) = server.as_ref() {
            let _ = server.broadcast(&IpcMessage::SyncStateResponse {
                seq_id: self.ipc.next_seq(),
                output_mode,
                keyboard_layout,
            });
        }
    }

    /// Applies one message from the TSF service.
    fn handle_ipc_message(&self, message: IpcMessage) {
        match message {
            IpcMessage::WindowsProfileActivated {
                seq_id,
                activated_profile,
            } => {
                if seq_id < self.ipc.seq.get() {
                    return;
                }
                if let Some((expected, deadline)) = self.ipc.pending_profile.get() {
                    if Instant::now() >= deadline {
                        self.ipc.pending_profile.set(None);
                    } else if activated_profile != expected {
                        // Ignore a transient activation until the one this bar
                        // requested arrives.
                        let (output_mode, keyboard_layout) = {
                            let state = self.state.borrow();
                            (state.engine_output_mode(), state.engine_keyboard_layout())
                        };
                        self.send_ipc_state(output_mode, keyboard_layout);
                        return;
                    } else {
                        // This is the echo of the bar's own switch. Keep the
                        // local mode intact: ANSI shares native English in
                        // Windows, so reverse-mapping it here would drop ANSI.
                        self.ipc.pending_profile.set(None);
                        self.ipc.last_profile.set(Some(activated_profile));
                        let (output_mode, keyboard_layout) = {
                            let state = self.state.borrow();
                            (state.engine_output_mode(), state.engine_keyboard_layout())
                        };
                        self.send_ipc_state(output_mode, keyboard_layout);
                        return;
                    }
                }
                self.note_locale_switch();
                if self.ipc.last_profile.replace(Some(activated_profile)) == Some(activated_profile)
                {
                    let (output_mode, keyboard_layout) = {
                        let state = self.state.borrow();
                        (state.engine_output_mode(), state.engine_keyboard_layout())
                    };
                    self.send_ipc_state(output_mode, keyboard_layout);
                    return;
                }
                let (output_mode, keyboard_layout, changed, layout_changed, is_bangla) = {
                    let mut state = self.state.borrow_mut();
                    let before = state.clone();
                    let (output_mode, keyboard_layout, layout_changed) =
                        state.apply_windows_profile(activated_profile);
                    let changed = *state != before;
                    let is_bangla = state.is_bangla;
                    (
                        output_mode,
                        keyboard_layout,
                        changed,
                        layout_changed,
                        is_bangla,
                    )
                };
                if changed {
                    let foreground = crate::window_mode::foreground_app_window();
                    let snapshot = {
                        let state = self.state.borrow();
                        let options = self.options.borrow();
                        state_from_bar(&state, &options.ansi_encoding)
                    };
                    if foreground != 0 {
                        self.window_modes
                            .borrow_mut()
                            .remember(foreground, snapshot);
                    } else {
                        self.window_modes.borrow_mut().remember_current(snapshot);
                    }
                    avro_ipc::publish_keyboard_mode(is_bangla);
                    self.push_state();
                    if layout_changed {
                        let label = self.state.borrow().active_layout.clone();
                        self.ipc.applying_remote.set(true);
                        self.ui
                            .invoke_layout_selected(SharedString::from(label.as_str()));
                        self.ipc.applying_remote.set(false);
                    }
                }
                self.send_ipc_state(output_mode, keyboard_layout);
            }
            IpcMessage::QueryCurrentState { seq_id } => {
                if seq_id > self.ipc.seq.get() {
                    self.ipc.seq.set(seq_id);
                }
                let (output_mode, keyboard_layout) = {
                    let state = self.state.borrow();
                    (state.engine_output_mode(), state.engine_keyboard_layout())
                };
                self.send_ipc_state(output_mode, keyboard_layout);
            }
            _ => {}
        }
    }

    /// The bar's logical size.
    #[must_use]
    pub fn bar_size(&self) -> (u32, u32) {
        BAR_SIZE
    }

    /// Wires the emblem drag, the menus and the exit button.
    fn wire_drag(&self, positions: &Rc<PositionStore>) {
        let drag: Rc<Cell<Option<Drag>>> = Rc::new(Cell::new(None));
        let weak = self.ui.as_weak();
        let start_drag = Rc::clone(&drag);
        self.ui.on_drag_start(move |x, y| {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let scale = win.window().scale_factor();
            start_drag.set(Some(Drag {
                grab_x: x * scale,
                grab_y: y * scale,
                moved: false,
            }));
        });
        let weak = self.ui.as_weak();
        let move_drag = Rc::clone(&drag);
        self.ui.on_drag_move(move |x, y| {
            let (Some(mut drag), Some(win)) = (move_drag.get(), weak.upgrade()) else {
                return;
            };
            let window = win.window();
            let scale = window.scale_factor();
            let position = window.position();
            let cursor_x = position.x as f32 + x * scale;
            let cursor_y = position.y as f32 + y * scale;
            let new_left = (cursor_x - drag.grab_x).round() as i32;
            // `FormMouseMove`'s XP snap workaround: a drag cannot go above 0.
            let new_top = ((cursor_y - drag.grab_y).round() as i32).max(0);
            let wanted = BarPosition {
                x: new_left,
                y: new_top,
            };
            let size = (
                (BAR_SIZE.0 as f32 * scale).round() as i32,
                (BAR_SIZE.1 as f32 * scale).round() as i32,
            );
            let area = topbar_position::work_area_for(wanted, size);
            let snapped = topbar_position::snap(wanted, size, area);
            // VCL compares the raw (top-clamped) target with the window's
            // current, possibly snapped, position; even a one-pixel move while
            // stuck to an edge marks the drag as moved.
            if wanted.x != position.x || wanted.y != position.y {
                drag.moved = true;
            }
            if snapped.x != position.x || snapped.y != position.y {
                window.set_position(PhysicalPosition::new(snapped.x, snapped.y));
            }
            move_drag.set(Some(drag));
        });
        let end_drag = Rc::clone(&drag);
        let store = Rc::clone(positions);
        let weak = self.ui.as_weak();
        let tools_menu = self.tools_menu.clone();
        self.ui.on_drag_end(move || {
            let Some(drag) = end_drag.take() else {
                return;
            };
            let Some(win) = weak.upgrade() else {
                return;
            };
            let position = win.window().position();
            store.save_position(BarPosition {
                x: position.x,
                y: position.y,
            });
            // `FormMouseUp`: a left release that did not move opens the main
            // menu; a drag that moved leaves it closed.
            if !drag.moved {
                show_main_menu(&win, tools_menu.as_ref());
            }
        });
        let store = Rc::clone(positions);
        let weak = self.ui.as_weak();
        let tools_menu = self.tools_menu.clone();
        let hint = Rc::clone(&self.hint);
        topbar_cursor::set_handler(move |event| {
            let Some(win) = weak.upgrade() else {
                return;
            };
            match event {
                topbar_cursor::NativeDragEvent::Press { .. } => {
                    hint.cancel();
                    win.set_context_open(false);
                    win.set_open_menu(0);
                }
                topbar_cursor::NativeDragEvent::End {
                    moved,
                    emblem,
                    x,
                    y,
                } => {
                    store.save_position(BarPosition { x, y });
                    if !moved && emblem {
                        show_main_menu(&win, tools_menu.as_ref());
                    }
                }
                topbar_cursor::NativeDragEvent::RightClick { emblem } => {
                    if emblem {
                        show_main_menu(&win, tools_menu.as_ref());
                    } else {
                        hint.cancel();
                        win.set_context_open(false);
                        win.set_open_menu(0);
                    }
                }
            }
        });
        let store = Rc::clone(positions);
        let weak = self.ui.as_weak();
        self.ui.on_jump_to_top(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let window = win.window();
            let x = window.position().x;
            window.set_position(PhysicalPosition::new(x, 0));
            store.save_position(BarPosition { x, y: 0 });
        });
        self.ui.on_exit_requested(|| {
            let _ = slint::quit_event_loop();
        });
    }

    /// Wires the nine controls' hints and clicks.
    ///
    /// The behaviour is per id — this is the one place that knows what a button
    /// *does* — while the artwork and geometry are the `.slint` file's.
    fn wire_controls(&self) {
        // Hover and press drive the popup hint the way `TTopBar` drives its
        // `THintWindow`: entering a control arms it, leaving or pressing
        // cancels it, and releasing does not re-arm it until the pointer has
        // left and entered again.
        let hint = Rc::clone(&self.hint);
        let mode_key = Rc::clone(&self.mode_key);
        self.ui.on_control_state(move |id, state| {
            if state == 1 {
                if !hint.menu_open() {
                    let text = hint_for(id.as_str(), &mode_key.borrow());
                    hint.arm(text, id.as_str() == "avro-icon");
                }
            } else {
                hint.cancel();
            }
        });
        // One dispatcher serves every mouse button: Delphi's image handlers
        // act on MouseUp regardless of button, except the emblem (left drags)
        // and the layout viewer (left opens the viewer, other buttons open the
        // layout menu).
        let weak = self.ui.as_weak();
        let state = Rc::clone(&self.state);
        let close_button_mode = Rc::clone(&self.close_button_mode);
        let tools_menu = self.tools_menu.clone();
        let options = Rc::clone(&self.options);
        let dispatch: ControlDispatch = Rc::new(move |id, left_button| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let close_panels = || {
                ui.set_context_open(false);
                ui.set_open_menu(0);
            };
            match id {
                "avro-icon" => {
                    if !left_button {
                        show_main_menu(&ui, tools_menu.as_ref());
                    }
                }
                "keyboard-mode" => {
                    close_panels();
                    let now = !ui.get_is_bangla();
                    ui.set_is_bangla(now);
                    state.borrow_mut().is_bangla = now;
                    ui.invoke_mode_toggled(now);
                }
                "keyboard-layout" => toggle_layout_menu(&ui, 35.0),
                "layout-viewer" => {
                    if left_button {
                        close_panels();
                        ui.invoke_open_layout_viewer();
                    } else {
                        toggle_layout_menu(&ui, 92.0);
                    }
                }
                "avro-mouse" => {
                    close_panels();
                    ui.invoke_open_avro_mouse();
                }
                "tools" => {
                    if let Some(host) = tools_menu.as_ref() {
                        close_panels();
                        show_tools_menu(&ui, host, &options);
                    } else {
                        let open = ui.get_open_menu() == 4;
                        ui.set_context_open(false);
                        ui.set_open_menu(if open { 0 } else { 4 });
                    }
                }
                "web" => {
                    if let Some(host) = tools_menu.as_ref() {
                        close_panels();
                        show_web_menu(&ui, host);
                    } else {
                        let open = ui.get_open_menu() == 5;
                        ui.set_context_open(false);
                        ui.set_open_menu(if open { 0 } else { 5 });
                    }
                }
                "help" => {
                    if let Some(host) = tools_menu.as_ref() {
                        close_panels();
                        show_help_menu(&ui, host);
                    } else {
                        ui.set_context_open(false);
                        ui.set_open_menu(if ui.get_open_menu() == 8 { 0 } else { 8 });
                    }
                }
                "exit" => match close_button_mode.get() {
                    1 => {
                        close_panels();
                        ui.invoke_exit_requested();
                    }
                    0 => {
                        close_panels();
                        ui.invoke_tray_requested();
                    }
                    _ => {
                        if let Some(host) = tools_menu.as_ref() {
                            close_panels();
                            show_exit_menu(&ui, host);
                        } else {
                            let open = ui.get_open_menu() == 7;
                            ui.set_context_open(false);
                            ui.set_open_menu(if open { 0 } else { 7 });
                        }
                    }
                },
                _ => {}
            }
        });
        let dispatch_left = Rc::clone(&dispatch);
        self.ui
            .on_control_clicked(move |id| dispatch_left(id.as_str(), true));
        let dispatch_right = Rc::clone(&dispatch);
        self.ui
            .on_control_right_clicked(move |id| dispatch_right(id.as_str(), false));
        // A click on another bar control while the Slint layout menu is open
        // closes that menu and performs the clicked control's action, so
        // switching menus takes one click. Clicking the owning control only
        // closes.
        let weak = self.ui.as_weak();
        self.ui.on_menu_bar_click(move |left, x, y, owner| {
            let Some(id) = control_id_at_logical(x, y) else {
                return;
            };
            if id == owner.as_str() {
                return;
            }
            let weak = weak.clone();
            after_buttons_released(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let weak = ui.as_weak();
                // Let Slint apply the closed layout (and shrink the window)
                // before a forwarded native menu opens its modal loop.
                slint::Timer::single_shot(Duration::from_millis(30), move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    invoke_control_action(&ui, id, left);
                });
            });
        });
        // A layout row's right click opens the five actions beside it.
        let weak = self.ui.as_weak();
        let tools_menu = self.tools_menu.clone();
        let commands = Rc::clone(&self.layout_commands);
        self.ui.on_layout_context_requested(move |layout| {
            if let Some(host) = tools_menu.as_ref() {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let host = Rc::clone(host);
                let commands = Rc::clone(&commands);
                defer_native_menu(&ui, move |ui| {
                    let labels = [
                        ("Edit", Some("context-edit.svg")),
                        ("Export", Some("context-export.svg")),
                        ("Check For Update", Some("context-update.svg")),
                        ("Read Description", Some("context-description.svg")),
                        ("Set Direct Shortcut", Some("context-shortcut.svg")),
                        ("Delete", Some("context-delete.svg")),
                    ];
                    let (x, y) = crate::native_menu::cursor_position();
                    begin_native_menu();
                    let chosen = crate::native_menu::show_simple_menu(host.hwnd(), x, y, &labels);
                    let drag_handoff = take_native_drag_handoff();
                    finish_native_menu(ui);
                    if drag_handoff {
                        return;
                    }
                    if let Some(idx) = chosen {
                        let action = labels[idx].0;
                        if let Some(f) = commands.borrow().as_ref() {
                            f(action, &layout);
                        }
                    }
                });
            } else if let Some(ui) = weak.upgrade() {
                ui.set_context_layout(layout);
                ui.set_open_menu(9);
            }
        });
        // The five actions are the shell's: the bar reports which one was
        // chosen for which layout and leaves the work to `bind_layout_commands`.
        let weak = self.ui.as_weak();
        let commands = Rc::clone(&self.layout_commands);
        self.ui.on_layout_context_command(move |action, layout| {
            if let Some(ui) = weak.upgrade() {
                ui.set_open_menu(0);
            }
            if let Some(f) = commands.borrow().as_ref() {
                f(&action, &layout);
            }
        });

        // The fade: Slint's hover and menu reports wake the timer at once, while
        // the timer itself reads the real cursor and foreground window the way
        // the original does.
        let parts = self.loop_parts();
        self.ui.on_hover_changed(move |hovered| {
            let mut state = parts.transparency.get();
            state.hovered = hovered;
            parts.transparency.set(state);
            if let Some(ui) = parts.ui_weak.upgrade() {
                tick_transparency(&ui, &parts.transparency, Instant::now());
                rearm_transparency_loop(&ui, &parts);
            }
        });
        let parts = self.loop_parts();
        let hint = Rc::clone(&self.hint);
        self.ui.on_menu_changed(move |open| {
            hint.set_menu_open(open);
            if let Some(ui) = parts.ui_weak.upgrade() {
                tick_transparency(&ui, &parts.transparency, Instant::now());
                rearm_transparency_loop(&ui, &parts);
            }
        });

        // A right-click on any menu row opens the six-item context menu at the
        // pointer. The window grows to keep that panel visible.
        let weak = self.ui.as_weak();
        self.ui
            .global::<generated::MenuContext>()
            .on_request(move |kind, label, x, y| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                if kind.is_empty() {
                    return;
                }
                ui.set_context_kind(kind);
                ui.set_context_target(label);
                ui.set_context_x(x);
                ui.set_context_y(y);
                ui.set_context_open(true);
            });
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

    /// Pushes the Settings dialog's options into the bar (`docs/DECISIONS.md`
    /// R-D50).
    ///
    /// The dialog owns the record and the bar is a view of it, so this is where
    /// the bar's option properties are written.
    pub fn apply_options(&self, options: &crate::settings_file::DialogSettings) {
        *self.mode_key.borrow_mut() = crate::hotkey::display_setting(&options.hotkey_mode_switch);
        self.locale_follow.set(options.auto_change_input_locale);
        {
            let mut state = self.state.borrow_mut();
            state.output_unicode = !options.output_as_ansi;
            state.ignore_capslock = options.ignore_caps_lock;
        }
        *self.options.borrow_mut() = options.clone();
        crate::shell_options::apply_to_bar(options, self);
        self.remember_current_state();
        self.broadcast_engine_state();
    }

    /// Tells the language follower that Avro is switching Windows' input
    /// language, so the report of the old language while the request settles is
    /// not treated as an external change.
    pub fn note_locale_switch(&self) {
        self.locale_follower.borrow_mut().suppress(Instant::now());
    }

    /// Marks the profile a programmatic switch is targeting so an intermediate
    /// activation echo is not mistaken for a user change.
    pub fn note_profile_switch(&self, target: WindowsProfileKind) {
        let now = Instant::now();
        self.locale_follower.borrow_mut().suppress(now);
        self.ipc.pending_profile.set(Some((
            target,
            now + Duration::from_millis(PROFILE_SWITCH_SETTLE_MS),
        )));
    }

    /// Flips the keyboard mode as the mode button and the mode hotkey do.
    pub fn toggle_mode(&self) {
        let now = !self.ui.get_is_bangla();
        self.ui.set_is_bangla(now);
        self.state.borrow_mut().is_bangla = now;
        self.remember_current_state();
        self.ui.invoke_mode_toggled(now);
    }

    /// Selects a layout by its menu label and notifies the session.
    pub fn select_layout(&self, label: &str) {
        if self.state.borrow_mut().select_layout(label) {
            self.remember_current_state();
            self.push_state();
            self.ui.invoke_layout_selected(SharedString::from(label));
        }
    }

    /// Shows the layout saved in the settings file without firing the
    /// selection callback, so startup does not rewrite the file.
    pub fn sync_layout(&self, id: &str, name: &str) {
        let changed = {
            let mut state = self.state.borrow_mut();
            state.select_layout_id(id, name)
        };
        if changed {
            self.push_state();
            self.broadcast_engine_state();
        }
    }

    /// Re-reads the layouts folder into the menu models.
    pub fn reload_layouts(&self) {
        let layouts = layout_labels();
        self.ui.set_layouts(model(strings(&layouts)));
        let (bangla_layouts, other_layouts) = group_layouts(layouts.get(1..).unwrap_or_default());
        self.ui.set_bangla_layouts(model(strings(&bangla_layouts)));
        self.ui.set_other_layouts(model(strings(&other_layouts)));
    }

    /// Advances to the next layout in the catalog, for the layout-switch hotkey.
    pub fn cycle_layout(&self) {
        let labels = layout_labels();
        if labels.is_empty() {
            return;
        }
        let current = self.state.borrow().active_layout.clone();
        let next = labels
            .iter()
            .position(|label| *label == current)
            .map_or(0, |index| (index + 1) % labels.len());
        if let Some(label) = labels.get(next) {
            self.select_layout(label);
        }
    }

    /// Sets what the Top Bar's X button does: `0` minimize to tray, `1` close
    /// Avro Keyboard, `2` show the exit menu.
    pub fn set_close_button_mode(&self, mode: i32) {
        self.close_button_mode.set(mode);
    }

    /// Sets the mode-switch scope: `0` global, `1` per application window.
    pub fn set_mode_scope(&self, scope: i32) {
        self.window_modes.borrow_mut().set_scope(scope);
    }

    /// Hides the bar to the system tray, as the X button's minimize mode and
    /// "Jump to system tray" do.
    pub fn hide_to_tray(&self) {
        self.ui.set_open_menu(0);
        self.ui.set_context_open(false);
        let _ = self.ui.hide();
        self.pause_transparency();
        trim_idle_working_set();
        if let Some(path) = settings_file() {
            let _ = crate::settings_file::save_last_ui_bar(&path, false);
        }
    }

    /// Shows the bar again from the system tray.
    pub fn show_bar(&self) {
        crate::window_mode::observe_foreground();
        let _ = self.ui.show();
        // The bar comes back as a new native window (the backend throws the old
        // one away when it is hidden, so the software renderer starts with an
        // empty surface), and a new window has neither the bar's alpha nor the
        // emblem's cursor. Both are applied again here; the alpha waits for
        // the window to exist, and the cursor retries until it does.
        let mut state = self.transparency.get();
        state.applied = None;
        state.idle_since = None;
        state.last_idle_trim = None;
        self.transparency.set(state);
        tick_transparency(&self.ui, &self.transparency, Instant::now());
        self.resume_transparency();
        install_cursor_until_ready(ALPHA_TRIES);
        if let Some(path) = settings_file() {
            let _ = crate::settings_file::save_last_ui_bar(&path, true);
        }
    }

    /// Re-applies the fade after the settings changed its opacity (R-D53).
    ///
    /// The activity is whatever the window last reported, so this only has to
    /// recompute the alpha: a user who drags the transparency slider sees the
    /// bar change while it is idle, without moving the pointer.
    pub fn refresh_transparency(&self) {
        let now = Instant::now();
        let mut state = self.transparency.get();
        state.enable_time.get_or_insert(now);
        let fade = self.ui.get_semi_transparent();
        let level = u8::try_from(self.ui.get_transparency_level().clamp(0, 255)).unwrap_or(80);
        if !fade {
            state.active = true;
            state.target = 255;
            state.next_step = Some(now);
        } else if state.active {
            state.target = 255;
        } else {
            state.target = level;
            state.next_step = Some(now);
        }
        state.applied = None;
        self.transparency.set(state);
        tick_transparency(&self.ui, &self.transparency, now);
        if self.transparency_visible.get() {
            self.rearm_transparency();
        }
    }

    /// Wires the four settings the bar can change.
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
        let ipc = Rc::clone(&self.ipc);
        let modes = Rc::clone(&self.window_modes);
        let options = Rc::clone(&self.options);
        self.ui.on_mode_toggled(move |is_bangla| {
            state.borrow_mut().is_bangla = is_bangla;
            remember_window_state(&state, &options, &modes);
            avro_ipc::publish_keyboard_mode(is_bangla);
            broadcast_topbar_state(&state, &ipc);
            on_mode_toggle(is_bangla);
        });
        let state = Rc::clone(&self.state);
        let ipc = Rc::clone(&self.ipc);
        let modes = Rc::clone(&self.window_modes);
        let options = Rc::clone(&self.options);
        self.ui.on_layout_selected(move |label| {
            state.borrow_mut().select_layout(label.as_str());
            remember_window_state(&state, &options, &modes);
            broadcast_topbar_state(&state, &ipc);
            on_layout_select(label.to_string());
        });
        let state = Rc::clone(&self.state);
        let ipc = Rc::clone(&self.ipc);
        let modes = Rc::clone(&self.window_modes);
        let options = Rc::clone(&self.options);
        self.ui.on_output_mode_changed(move |unicode| {
            state.borrow_mut().set_output_unicode(unicode);
            remember_window_state(&state, &options, &modes);
            broadcast_topbar_state(&state, &ipc);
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
    pub fn bind_menu_commands<F>(&self, on_command: F)
    where
        F: Fn(String) + 'static,
    {
        self.ui
            .on_menu_command(move |label| on_command(label.to_string()));
    }

    /// Answers the layout row's context menu: the action the user chose
    /// (`Edit`, `Export`, `Check For Update`, `Read Description`,
    /// `Set Direct Shortcut`, `Delete`) and the layout it was invoked on.
    ///
    /// The bar does not act on any of the six itself. Editing and deleting a
    /// layout are writes to files the shell's own layout editor owns, and a demo
    /// binary printing the pair is what this hook is for until one exists.
    pub fn bind_layout_commands<F>(&self, on_command: F)
    where
        F: Fn(&str, &str) + 'static,
    {
        *self.layout_commands.borrow_mut() = Some(Box::new(on_command));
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
        self.remember_current_state();
        self.push_state();
        self.broadcast_engine_state();
    }

    /// Shows the bar and runs the event loop until `slint::quit_event_loop()`.
    ///
    /// The loop keeps running while the bar is hidden in the system tray.
    ///
    /// # Errors
    ///
    /// [`slint::PlatformError`] when the backend cannot run.
    pub fn run(&self) -> Result<(), slint::PlatformError> {
        crate::window_mode::observe_foreground();
        self.ui.show()?;
        self.schedule_startup_trim();
        slint::run_event_loop_until_quit()
    }

    /// Runs the event loop with the bar hidden in the system tray.
    ///
    /// # Errors
    ///
    /// [`slint::PlatformError`] when the backend cannot run.
    pub fn run_hidden(&self) -> Result<(), slint::PlatformError> {
        self.schedule_startup_trim();
        slint::run_event_loop_until_quit()
    }

    /// Trims once the startup splash and first paint have settled.
    ///
    /// The idle fade loop already trims after its five-second inactivity
    /// window; this one-shot makes sure a host started straight into the tray
    /// (or with a splash) reaches the same low working set even if no fade
    /// timer ever runs.
    fn schedule_startup_trim(&self) {
        slint::Timer::single_shot(Duration::from_secs(2), crate::memory::trim_process_memory);
    }
}

/// The menu labels the layout dropdown offers, in order.
#[must_use]
pub fn layout_labels() -> Vec<String> {
    crate::layouts::labels()
}

/// Every layout the menu offers.
///
/// The list comes from the layouts folder when it is seeded, and from the
/// compiled-in shipped layouts before that.
#[must_use]
pub fn discover_layouts() -> Vec<String> {
    layout_labels()
}

/// Splits the fixed layouts into the menu's two submenus.
///
/// The built-in phonetic mode is not in `layouts` here — it gets its own row —
/// so this only groups the rest by the language their label names: a name that
/// mentions Arabic or English is offered under "Other Layouts", everything else
/// under "Bangla Layouts". A list that is entirely Bangla therefore gets no
/// second group rather than an empty submenu.
#[must_use]
pub fn group_layouts(layouts: &[String]) -> (Vec<String>, Vec<String>) {
    let mut bangla = Vec::new();
    let mut other = Vec::new();
    for label in layouts {
        let lower = label.to_lowercase();
        if lower.contains("arabic") || lower.contains("english") {
            other.push(label.clone());
        } else {
            bangla.push(label.clone());
        }
    }
    (bangla, other)
}

/// The settings file this session uses.
///
/// `AVRO_SETTINGS` overrides the real path, so a test or a harness can point the
/// bar at a temporary profile: nothing here writes `%APPDATA%\Avro\settings.json`
/// unless that is genuinely where the bar lives.
#[must_use]
pub fn settings_file() -> Option<std::path::PathBuf> {
    std::env::var_os("AVRO_SETTINGS")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(topbar_position::settings_path)
}

/// The nine ids, in the bar's own order.
#[must_use]
pub fn control_ids() -> &'static [&'static str] {
    &CONTROL_IDS
}

/// A Slint string model from owned strings.
fn strings(values: &[String]) -> Vec<SharedString> {
    values.iter().map(SharedString::from).collect()
}

/// A Slint model from a list of strings.
fn model(values: Vec<SharedString>) -> slint::ModelRc<SharedString> {
    slint::ModelRc::from(Rc::new(slint::VecModel::from(values)))
}
