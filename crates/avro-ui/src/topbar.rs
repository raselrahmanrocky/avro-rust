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
use crate::window_mode::WindowModes;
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
    let _ =
        crate::tsf_lifecycle::set_ansi_tip_visible(target_profile == WindowsProfileKind::AvroAnsi);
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
        sync_window_mode(&ui, &parts.state, &parts.window_modes);
        sync_locale_from_windows(
            &ui,
            &parts.state,
            &parts.window_modes,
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
        crate::topbar_transparency::release_foreground_to_app();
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

/// Applies the per-window keyboard mode memory when "Keyboard Mode Switching"
/// is set to "Per Application Window".
fn sync_window_mode(
    ui: &AvroTopBar,
    state: &Rc<RefCell<TopBarState>>,
    modes: &Rc<RefCell<WindowModes>>,
) {
    let foreground = crate::window_mode::foreground_app_window();
    if !modes.borrow().is_per_window() {
        return;
    }
    let current_mode = ui.get_is_bangla();
    let wanted = modes.borrow_mut().sync(foreground, current_mode);
    if let Some(wanted) = wanted
        && wanted != current_mode
    {
        ui.set_is_bangla(wanted);
        state.borrow_mut().is_bangla = wanted;
        ui.invoke_mode_toggled(wanted);
    }
}

/// Follows a language change made in Windows (Win+Space or the taskbar flyout)
/// back into the Top Bar.
fn sync_locale_from_windows(
    ui: &AvroTopBar,
    state: &Rc<RefCell<TopBarState>>,
    modes: &Rc<RefCell<WindowModes>>,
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
    modes.borrow_mut().remember(foreground, wanted);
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

/// One drag in progress: where the pointer grabbed the bar, in physical pixels,
/// and where the window was at that moment.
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
    /// Per-window keyboard mode memory for the Global output page's scope.
    window_modes: Rc<RefCell<WindowModes>>,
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
        if let Some(position) = settings.position {
            ui.window()
                .set_position(PhysicalPosition::new(position.x, position.y.max(0)));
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
            locale_follower: Rc::new(RefCell::new(LocaleFollower::default())),
            locale_follow: Rc::new(Cell::new(false)),
            ipc: Rc::new(IpcBridge::default()),
            idle_trimmer: slint::Timer::default(),
        };
        controller.wire_drag(&positions);
        controller.wire_controls();
        controller.start_transparency();
        controller.start_idle_trimmer();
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
        self.idle_trimmer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || {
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
        }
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
                        // A programmatic switch can pass through an intermediate
                        // profile (Avro ANSI bridges to native US), so ignore the
                        // transient activation until the requested one arrives.
                        let (output_mode, keyboard_layout) = {
                            let state = self.state.borrow();
                            (state.engine_output_mode(), state.engine_keyboard_layout())
                        };
                        self.send_ipc_state(output_mode, keyboard_layout);
                        return;
                    } else {
                        self.ipc.pending_profile.set(None);
                    }
                }
                self.note_locale_switch();
                let _ = crate::tsf_lifecycle::set_ansi_tip_visible(
                    activated_profile == WindowsProfileKind::AvroAnsi,
                );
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
                    self.window_modes
                        .borrow_mut()
                        .remember(foreground, is_bangla);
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

    /// Wires the drag handle, the menus and the exit button.
    fn wire_drag(&self, positions: &Rc<PositionStore>) {
        let drag: Rc<Cell<Option<Drag>>> = Rc::new(Cell::new(None));
        let weak = self.ui.as_weak();
        let start_drag = Rc::clone(&drag);
        self.ui.on_drag_start(move |x, y| {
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
        let weak = self.ui.as_weak();
        let move_drag = Rc::clone(&drag);
        self.ui.on_drag_move(move |x, y| {
            let (Some(drag), Some(win)) = (move_drag.get(), weak.upgrade()) else {
                return;
            };
            let window = win.window();
            let scale = window.scale_factor();
            let cursor_x = drag.left + x * scale;
            let cursor_y = drag.top + y * scale;
            let new_left = (cursor_x - drag.grab_x).round();
            // The magnet works while the pointer moves, not only on release: the
            // bar pulls itself to the top edge as it comes within reach, which is
            // what makes the edge feel like it holds the window (R-D51).
            let wanted = BarPosition {
                x: new_left as i32,
                y: (cursor_y - drag.grab_y).round() as i32,
            };
            let docking = topbar_position::is_docking(wanted);
            let snapped = topbar_position::snap(wanted);
            let new_top = snapped.y as f32;
            if win.get_docking() != docking {
                win.set_docking(docking);
            }
            window.set_position(PhysicalPosition::new(new_left as i32, new_top as i32));
            move_drag.set(Some(Drag {
                left: new_left,
                top: new_top,
                ..drag
            }));
        });
        let end_drag = Rc::clone(&drag);
        let store = Rc::clone(positions);
        let weak = self.ui.as_weak();
        self.ui.on_drag_end(move || {
            end_drag.set(None);
            let Some(win) = weak.upgrade() else {
                return;
            };
            if win.get_docking() {
                win.set_docking(false);
            }
            let position = win.window().position();
            // A release near the edge leaves the bar where the magnet put it, so
            // the stored position and the drawn one are the same number.
            let snapped = topbar_position::snap(BarPosition {
                x: position.x,
                y: position.y,
            });
            if snapped.y != position.y {
                win.window()
                    .set_position(PhysicalPosition::new(snapped.x, snapped.y));
            }
            store.save_position(BarPosition {
                x: snapped.x,
                y: snapped.y,
            });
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
        // A left click does what the icon names.
        let weak = self.ui.as_weak();
        let state = Rc::clone(&self.state);
        let close_button_mode = Rc::clone(&self.close_button_mode);
        self.ui.on_control_clicked(move |id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match id.as_str() {
                "avro-icon" => {}
                "keyboard-mode" => {
                    let now = !ui.get_is_bangla();
                    ui.set_is_bangla(now);
                    state.borrow_mut().is_bangla = now;
                    ui.invoke_mode_toggled(now);
                }
                "keyboard-layout" => {
                    let open = ui.get_open_menu() == 3;
                    ui.set_open_menu(if open { 0 } else { 3 });
                }
                "layout-viewer" => {
                    ui.set_open_menu(0);
                    ui.invoke_open_layout_viewer();
                }
                "avro-mouse" => {
                    ui.set_open_menu(0);
                    ui.invoke_open_avro_mouse();
                }
                "tools" => {
                    let open = ui.get_open_menu() == 4;
                    ui.set_open_menu(if open { 0 } else { 4 });
                }
                "web" => {
                    let open = ui.get_open_menu() == 5;
                    ui.set_open_menu(if open { 0 } else { 5 });
                }
                "help" => {
                    let open = ui.get_open_menu() == 6;
                    ui.set_open_menu(if open { 0 } else { 6 });
                }
                "exit" => match close_button_mode.get() {
                    1 => {
                        ui.set_open_menu(0);
                        ui.invoke_exit_requested();
                    }
                    0 => {
                        ui.set_open_menu(0);
                        ui.invoke_tray_requested();
                    }
                    _ => {
                        let open = ui.get_open_menu() == 7;
                        ui.set_open_menu(if open { 0 } else { 7 });
                    }
                },
                _ => {}
            }
        });
        // A right click opens the menu that belongs to the icon.
        let weak = self.ui.as_weak();
        self.ui.on_control_right_clicked(move |id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let menu = match id.as_str() {
                "layout-viewer" | "keyboard-layout" => 3,
                "avro-mouse" | "tools" => 4,
                "web" => 5,
                "help" => 6,
                "exit" => 7,
                _ => 0,
            };
            if menu != 0 {
                ui.set_open_menu(menu);
            }
        });
        // A layout row's right click opens the five actions beside it.
        let weak = self.ui.as_weak();
        self.ui.on_layout_context_requested(move |layout| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            ui.set_context_layout(layout);
            ui.set_open_menu(9);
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
        crate::shell_options::apply_to_bar(options, self);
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
        self.ui.invoke_mode_toggled(now);
    }

    /// Selects a layout by its menu label and notifies the session.
    pub fn select_layout(&self, label: &str) {
        if self.state.borrow_mut().select_layout(label) {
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
        self.ui.on_mode_toggled(move |is_bangla| {
            state.borrow_mut().is_bangla = is_bangla;
            avro_ipc::publish_keyboard_mode(is_bangla);
            broadcast_topbar_state(&state, &ipc);
            on_mode_toggle(is_bangla);
        });
        let state = Rc::clone(&self.state);
        let ipc = Rc::clone(&self.ipc);
        self.ui.on_layout_selected(move |label| {
            state.borrow_mut().select_layout(label.as_str());
            broadcast_topbar_state(&state, &ipc);
            on_layout_select(label.to_string());
        });
        let state = Rc::clone(&self.state);
        let ipc = Rc::clone(&self.ipc);
        self.ui.on_output_mode_changed(move |unicode| {
            state.borrow_mut().set_output_unicode(unicode);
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
