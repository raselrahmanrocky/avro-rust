//! The unified `Avro Keyboard.exe` entry point: Top Bar host, the
//! preference-selected typing backend (TSF only, low-level hook only, or Auto
//! with the hook as fallback), lazy Settings dialog, in-process Layout Viewer
//! and TSF registration helper in one binary.
//!
//! ```text
//! cargo run -p avro-ui --features topbar,settings --bin avro-keyboard
//! cargo run -p avro-ui --features topbar,settings --bin avro-keyboard -- --settings
//! cargo run -p avro-ui --features topbar,settings --bin avro-keyboard -- --layout-viewer bijoy-layout
//! ```
//!
//! With no arguments the Top Bar host runs with the system tray, the input
//! backend the saved preference selects and the lazy "Customize Avro Keyboard"
//! dialog. A later launch
//! of `--settings [page]` or `--layout-viewer [layout]` forwards the request to
//! the running host instead of starting another process; if no host is running
//! the same request is handled inside the new host. Neither flag starts a child
//! process. `--install-tsf` / `--uninstall-tsf` register or remove the text
//! service (a one-shot administrator helper that may spawn Windows' own
//! `regsvr32` / PowerShell tools, never another Avro keyboard instance).
//!
//! `--report-menus` prints the layout menu's geometry without opening a window,
//! which is how the numbers the `.slint` file computes can be checked on a
//! machine with no display.

// No console window is ever created, in debug or release builds. CLI helpers
// attach to the parent console only when they have something to print.
#![windows_subsystem = "windows"]

#[cfg(windows)]
use std::cell::{Cell, RefCell};
#[cfg(windows)]
use std::collections::VecDeque;
use std::rc::Rc;
#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use avro_ui::topbar::AvroTopBarController;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(String::as_str);
    if first.is_some_and(|flag| flag == "--report-menus") {
        attach_cli_console();
        report_menus();
        return Ok(());
    }

    match first {
        Some("--install-tsf") => {
            attach_cli_console();
            avro_ui::tsf_setup::install().map_err(std::io::Error::other)?;
            return Ok(());
        }
        Some("--uninstall-tsf") => {
            attach_cli_console();
            avro_ui::tsf_setup::uninstall().map_err(std::io::Error::other)?;
            return Ok(());
        }
        _ => {}
    }

    fresh_window_surfaces();

    // Acquire the process-wide single-instance mutex before any runtime flag is
    // interpreted. A second `--settings` or `--layout-viewer` launch is a short
    // command courier: it forwards one message to the already-running host and
    // exits. It never becomes a second keyboard host or opens a second window.
    #[cfg(windows)]
    let instance = SingleInstanceGuard::acquire();
    #[cfg(windows)]
    if instance.already_running {
        let _ = forward_runtime_command(&args);
        return Ok(());
    }

    run_host(&args).map_err(Into::into)
}

/// The Top Bar host: one bar window, tray icon, the preference-selected input
/// backend and lazy Settings dialog.
fn run_host(args: &[String]) -> Result<(), slint::PlatformError> {
    #[cfg(windows)]
    let lifecycle = LifecycleGuard::install();

    avro_ui::layouts::ensure_defaults();
    let controller = Rc::new(AvroTopBarController::new()?);

    // `AVRO_MENU=<menu>[:<submenu>]` opens a menu at startup. It is a
    // development seam, never written and never a preference: a popup can only
    // be seen by opening it, and a synthetic click cannot reach a window
    // manager's event loop, so this is how the menus are inspected.
    if let Some(spec) = std::env::var_os("AVRO_MENU") {
        let spec = spec.to_string_lossy().into_owned();
        let mut parts = spec.split(':');
        if let Some(menu) = parts.next().and_then(|value| value.parse::<i32>().ok()) {
            controller.window().set_open_menu(menu);
            if let Some(submenu) = parts.next().and_then(|value| value.parse::<i32>().ok()) {
                controller.window().set_submenu(submenu);
            }
        }
    }

    // The saved options drive what happens at startup: the Windows Run entry,
    // the splash, the tray mode and the ANSI warning.
    let path = avro_ui::topbar::settings_file();
    let mut startup = path
        .as_deref()
        .map(avro_ui::settings_file::load)
        .unwrap_or_default();
    avro_ui::system_settings::apply(&startup);

    if startup.output_as_ansi
        && startup.show_ansi_warning
        && !avro_ui::external::confirm(
            avro_ui::shell_options::ANSI_WARNING_TITLE,
            avro_ui::shell_options::ANSI_WARNING_TEXT,
        )
    {
        startup.output_as_ansi = false;
        if let Some(path) = &path {
            let _ = avro_ui::settings_file::save(path, &startup);
        }
    }

    // Reconcile the TSF profiles according to the saved input-engine
    // preference: hook-only removes them in favour of the native US keyboard,
    // TSF-only force-enables the Bangla profile, and Auto follows the enabled
    // set. The same pass removes profiles left behind by an earlier crash.
    let _ = avro_ui::tsf_lifecycle::reconcile_for_preference(
        startup.engine_preference(),
        &startup.enabled_profiles,
    );

    // The Settings window is not created here. The shell creates it on demand
    // when a menu or hotkey asks for it, and frees it again after closing.
    let shell = avro_ui::shell::Shell::new(&controller, path.clone())?;

    // The hook engine, when the preference asks for it, runs on its own thread.
    // Install the candidate UI host (which only posts into this bounded bridge)
    // and register the UI-side handlers before spawning it, so no early event
    // can be lost and a later preference change to Auto/hook-only can start the
    // hook safely. The popup window, fonts and renderer are not created until
    // the first suggestion.
    #[cfg(windows)]
    let hook_candidates = {
        let (sender, receiver) =
            avro_ui::event_bridge::channel(avro_ui::event_bridge::UI_EVENT_CAPACITY, || {
                let _ = slint::invoke_from_event_loop(pump_ui_events);
            });
        UI_RECEIVER.with(|slot| *slot.borrow_mut() = Some(receiver));
        UI_HANDLERS.with(|slot| {
            *slot.borrow_mut() = Some(UiHandlers {
                shell: Rc::clone(&shell),
                controller: Rc::clone(&controller),
            });
        });
        let host = avro_ui::hook_candidates::install(sender);
        pump_forwarded_commands();
        host
    };
    // Start the low-level hook only when the preference needs it. The
    // candidate host above is installed first, and TSF-only leaves the hook
    // completely uninstalled.
    #[cfg(windows)]
    let _ = avro_ui::input_engine::sync_hook(startup.engine_preference());

    // `--open-settings [page]` opens the Settings dialog at startup.
    if let Some(page) = open_settings_page(args) {
        shell.open_settings(page)?;
    }
    if let Some(choice) = layout_viewer_choice(args) {
        let _ = avro_ui::layout_viewer::open_in_process(choice.as_deref());
    }

    // Reconcile the bar with the shared mode the TSF/hook backends read. With
    // nothing published yet, start in Bangla so the bar and typing agree.
    let initial_bangla = avro_ipc::keyboard_mode().unwrap_or(true);
    controller.set_bangla_mode(initial_bangla);
    avro_ipc::publish_keyboard_mode(initial_bangla);

    // The tray icon backs "Minimize to the System Tray", "Jump to system tray"
    // and "At startup, run as System tray icon".
    let show_bar = Rc::downgrade(&controller);
    let tray = avro_ui::tray::install(
        move || {
            if let Some(bar) = show_bar.upgrade() {
                bar.show_bar();
            }
        },
        || {
            let _ = slint::quit_event_loop();
        },
    );

    let start_in_tray = tray.is_some()
        && match startup.startup_run_mode {
            1 => true,
            2 => path
                .as_deref()
                .is_some_and(|file| !avro_ui::settings_file::load_last_ui_bar(file)),
            _ => false,
        };
    if start_in_tray {
        controller.hide_to_tray();
    }

    controller.bind_launchers(
        || avro_ui::external::launch_tool(avro_ui::external::TOOL_LAYOUT_VIEWER),
        || avro_ui::external::launch_tool(avro_ui::external::TOOL_AVRO_MOUSE),
        || {
            let _ = avro_ui::external::open_target(avro_ui::shell_options::URL_OMICRONLAB);
        },
        || {
            let _ = avro_ui::external::open_target(avro_ui::shell_options::URL_TELEGRAM);
        },
        avro_ui::layouts::open_folder,
    );
    let tray_bar = Rc::downgrade(&controller);
    controller.bind_tray(move || {
        if let Some(bar) = tray_bar.upgrade() {
            bar.hide_to_tray();
        }
    });

    // The splash timer starts when the window is created, so it opens right
    // before the event loop: the whole splash duration is then visible.
    if startup.show_splash_at_startup {
        avro_ui::splash::show();
    }
    let result = if start_in_tray {
        controller.run_hidden()
    } else {
        controller.run()
    };
    #[cfg(windows)]
    cleanup_tsf_profiles();
    #[cfg(windows)]
    drop(lifecycle);
    drop(tray);
    #[cfg(windows)]
    avro_ui::input_engine::shutdown_hook();
    #[cfg(windows)]
    {
        // The hook thread has stopped posting by now. Destroy the popup and
        // release its fonts/surface before the shell and receiver go away.
        avro_ui::hook_candidates::shutdown();
        UI_HANDLERS.with(|slot| *slot.borrow_mut() = None);
        UI_RECEIVER.with(|slot| *slot.borrow_mut() = None);
        drop(hook_candidates);
    }
    drop(shell);
    result
}

#[cfg(windows)]
struct UiHandlers {
    shell: Rc<avro_ui::shell::Shell>,
    controller: Rc<AvroTopBarController>,
}

#[cfg(windows)]
thread_local! {
    /// The UI end of the bounded hook -> UI event bridge.
    static UI_RECEIVER: RefCell<Option<avro_ui::event_bridge::UiReceiver>> =
        const { RefCell::new(None) };
    /// The UI objects used to apply bridged commands. These are `Rc`s and stay
    /// strictly on the Slint/UI thread.
    static UI_HANDLERS: RefCell<Option<UiHandlers>> = const { RefCell::new(None) };
    /// Commands forwarded by a second launch before the UI is ready.
    static FORWARDED_COMMANDS: RefCell<VecDeque<ForwardedCommand>> =
        const { RefCell::new(VecDeque::new()) };
    /// Last hook heartbeat processed by the 400 ms typing-pause trimmer.
    static LAST_TYPING_GENERATION: Cell<u64> = const { Cell::new(0) };
}

#[cfg(windows)]
fn ui_handlers() -> Option<(Rc<avro_ui::shell::Shell>, Rc<AvroTopBarController>)> {
    UI_HANDLERS.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|handlers| (Rc::clone(&handlers.shell), Rc::clone(&handlers.controller)))
    })
}

/// Drains the hook-to-UI bridge. Always runs on the Slint/UI thread.
#[cfg(windows)]
fn pump_ui_events() {
    let mut events = Vec::new();
    let activity = UI_RECEIVER.with(|slot| {
        if let Some(receiver) = slot.borrow().as_ref() {
            receiver.begin_drain();
            receiver.drain(|event| events.push(event));
            receiver.activity_generation()
        } else {
            0
        }
    });
    for event in events {
        dispatch_ui_event(event);
    }
    if activity != LAST_TYPING_GENERATION.with(Cell::get) {
        LAST_TYPING_GENERATION.set(activity);
        avro_ui::memory::note_typing_activity();
    }
}

/// Applies one bridged command on the UI thread.
#[cfg(windows)]
fn dispatch_ui_event(event: avro_ui::event_bridge::UiEvent) {
    use avro_ui::event_bridge::UiEvent;
    match event {
        UiEvent::ShowCandidates(card) => avro_ui::hook_candidates::show_candidates(card),
        UiEvent::SetCandidateSelection(index) => {
            avro_ui::hook_candidates::set_candidate_selection(index);
        }
        UiEvent::HideCandidates => avro_ui::hook_candidates::hide_candidates(),
        UiEvent::TrimWorkingSet => avro_ui::memory::trim_process_memory_async(),
        UiEvent::ModeToggle(is_bangla) => {
            if let Some((_, controller)) = ui_handlers() {
                controller.window().set_is_bangla(is_bangla);
                controller.window().invoke_mode_toggled(is_bangla);
            }
        }
        UiEvent::OpenSettings(page) => {
            if let Some((shell, _)) = ui_handlers()
                && let Err(error) = shell.open_settings(page)
            {
                eprintln!("Settings dialog could not open: {error}");
            }
        }
        UiEvent::OpenLayoutViewer(choice) => {
            if !avro_ui::layout_viewer::open_in_process(choice.as_deref()) {
                eprintln!("Layout Viewer could not be opened");
            }
        }
        UiEvent::ShowTopBar => {
            if let Some((_, controller)) = ui_handlers() {
                controller.show_bar();
            }
        }
        UiEvent::Exit => {
            let _ = slint::quit_event_loop();
        }
    }
}

/// A runtime command forwarded by a second invocation of the executable.
#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq)]
enum ForwardedCommand {
    OpenSettings(i32),
    OpenLayoutViewer(Option<String>),
    ShowTopBar,
}

#[cfg(windows)]
const FORWARD_OPEN_SETTINGS: usize = 1;
#[cfg(windows)]
const FORWARD_OPEN_LAYOUT_VIEWER: usize = 2;
#[cfg(windows)]
const FORWARD_SHOW_TOPBAR: usize = 3;

#[cfg(windows)]
fn command_from_args(args: &[String]) -> ForwardedCommand {
    match args.first().map(String::as_str) {
        Some("--settings" | "--open-settings") => {
            let page = args
                .get(1)
                .and_then(|value| value.parse::<i32>().ok())
                .unwrap_or_default()
                .clamp(0, 6);
            ForwardedCommand::OpenSettings(page)
        }
        Some("--layout-viewer") => ForwardedCommand::OpenLayoutViewer(
            args.get(1)
                .filter(|value| !value.starts_with("--"))
                .cloned(),
        ),
        _ => ForwardedCommand::ShowTopBar,
    }
}

#[cfg(windows)]
fn encode_forwarded_command(command: &ForwardedCommand) -> (usize, Vec<u8>) {
    match command {
        ForwardedCommand::OpenSettings(page) => {
            (FORWARD_OPEN_SETTINGS, page.to_le_bytes().to_vec())
        }
        ForwardedCommand::OpenLayoutViewer(choice) => (
            FORWARD_OPEN_LAYOUT_VIEWER,
            choice.as_deref().unwrap_or_default().as_bytes().to_vec(),
        ),
        ForwardedCommand::ShowTopBar => (FORWARD_SHOW_TOPBAR, Vec::new()),
    }
}

#[cfg(windows)]
fn decode_forwarded_command(kind: usize, bytes: &[u8]) -> Option<ForwardedCommand> {
    match kind {
        FORWARD_OPEN_SETTINGS if bytes.len() >= 4 => {
            let page = i32::from_le_bytes(bytes.get(..4)?.try_into().ok()?).clamp(0, 6);
            Some(ForwardedCommand::OpenSettings(page))
        }
        FORWARD_OPEN_SETTINGS => Some(ForwardedCommand::OpenSettings(0)),
        FORWARD_OPEN_LAYOUT_VIEWER => {
            Some(ForwardedCommand::OpenLayoutViewer(if bytes.is_empty() {
                None
            } else {
                Some(String::from_utf8_lossy(bytes).into_owned())
            }))
        }
        FORWARD_SHOW_TOPBAR => Some(ForwardedCommand::ShowTopBar),
        _ => None,
    }
}

#[cfg(windows)]
fn queue_forwarded_command(command: ForwardedCommand) {
    FORWARDED_COMMANDS.with(|queue| queue.borrow_mut().push_back(command));
    // Called from the lifecycle WndProc on the UI thread. When the event loop
    // is not running yet this returns an error and the queue is pumped when the
    // handlers are registered in `run_host`.
    let _ = slint::invoke_from_event_loop(pump_forwarded_commands);
}

#[cfg(windows)]
fn pump_forwarded_commands() {
    if ui_handlers().is_none() {
        return;
    }
    let commands: Vec<ForwardedCommand> =
        FORWARDED_COMMANDS.with(|queue| queue.borrow_mut().drain(..).collect());
    for command in commands {
        let event = match command {
            ForwardedCommand::OpenSettings(page) => {
                avro_ui::event_bridge::UiEvent::OpenSettings(page)
            }
            ForwardedCommand::OpenLayoutViewer(choice) => {
                avro_ui::event_bridge::UiEvent::OpenLayoutViewer(choice)
            }
            ForwardedCommand::ShowTopBar => avro_ui::event_bridge::UiEvent::ShowTopBar,
        };
        dispatch_ui_event(event);
    }
}

/// Sends one runtime command to the already-running host and returns whether
/// Windows delivered it. Used only by the short-lived second invocation.
#[cfg(windows)]
fn forward_runtime_command(args: &[String]) -> bool {
    let Some(window) = find_lifecycle_window() else {
        return false;
    };
    let command = command_from_args(args);
    let (kind, payload) = encode_forwarded_command(&command);
    let data = CopyDataStruct {
        kind,
        bytes: u32::try_from(payload.len()).unwrap_or(0),
        data: payload.as_ptr().cast(),
    };
    let mut result = 0usize;
    // SAFETY: `data` and its payload buffer live for the synchronous call; the
    // receiver copies the bytes before returning. The timeout prevents a hung
    // host from wedging a CLI invocation forever.
    unsafe {
        SendMessageTimeoutW(
            window,
            LIFECYCLE_COPYDATA_MESSAGE,
            0,
            (&raw const data) as isize,
            SMTO_ABORTIFHUNG,
            1500,
            &raw mut result,
        ) != 0
    }
}

#[cfg(windows)]
fn find_lifecycle_window() -> Option<isize> {
    let class: Vec<u16> = LIFECYCLE_CLASS_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    for _ in 0..10 {
        // SAFETY: the class string is NUL-terminated and lives for the call.
        let window = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        if window != 0 {
            return Some(window);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    None
}

/// Makes every window start its next show with a fresh drawing surface.
///
/// The software renderer keeps a cache of what it has already painted and only
/// repaints the parts that changed. That cache survives a hide, but Windows
/// does not: a hidden window's pixels are thrown away, so a window that is
/// shown again comes back with nothing but the stale cache — a blank white
/// window. Slint's own answer to this is to throw the native window away when
/// it is hidden, which is what this switch asks the backend to do; the next
/// show then starts from an empty surface and is painted in full.
///
/// The window that comes back is a new native window, so the app's own window
/// customisations (the bar's alpha and its emblem cursor) are applied again
/// when it is shown.
fn fresh_window_surfaces() {
    // SAFETY: no thread has been started yet, so nothing else can read the
    // environment while it is written.
    unsafe { std::env::set_var("SLINT_DESTROY_WINDOW_ON_HIDE", "1") };
}

/// Reconnects the CLI's standard streams to the parent terminal.
///
/// Release builds use the Windows GUI subsystem so starting the keyboard host
/// never opens a console window. The command-line helpers still print status,
/// so when they were not started with redirected handles they attach to their
/// parent's console and bind `CONOUT$` as their output and error streams.
#[cfg(all(windows, not(debug_assertions)))]
fn attach_cli_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
        fn GetStdHandle(which: u32) -> isize;
        fn SetStdHandle(which: u32, handle: isize) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const core::ffi::c_void,
            disposition: u32,
            flags: u32,
            template: isize,
        ) -> isize;
    }

    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const STD_OUTPUT_HANDLE: u32 = u32::MAX - 10;
    const STD_ERROR_HANDLE: u32 = u32::MAX - 11;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ_WRITE: u32 = 0x0000_0003;
    const OPEN_EXISTING: u32 = 3;

    let invalid = |handle: isize| handle == 0 || handle == -1;
    if !invalid(unsafe { GetStdHandle(STD_OUTPUT_HANDLE) })
        && !invalid(unsafe { GetStdHandle(STD_ERROR_HANDLE) })
    {
        return;
    }
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        return;
    }
    let name = [
        u16::from(b'C'),
        u16::from(b'O'),
        u16::from(b'N'),
        u16::from(b'O'),
        u16::from(b'U'),
        u16::from(b'T'),
        u16::from(b'$'),
        0,
    ];
    let console = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        )
    };
    if invalid(console) {
        return;
    }
    for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        if invalid(unsafe { GetStdHandle(which) }) {
            let _ = unsafe { SetStdHandle(which, console) };
        }
    }
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn attach_cli_console() {}

/// `--report-menus`: the layout menu's geometry, without a window.
///
/// The menu has no bitmap to inspect — it is drawn by the window — so this
/// prints the numbers the `.slint` file computes: the panel's rows and height,
/// and the two submenus' sizes.
fn report_menus() {
    let layouts = avro_ui::topbar::discover_layouts();
    let files = layouts.get(1..).unwrap_or_default();
    let (bangla, other) = avro_ui::topbar::group_layouts(files);
    // The `.slint` file's formula, restated here because this report is what
    // proves the two agree: a row is 22 px and the panel adds a 6 px rule and
    // 6 px of padding.
    let row = 22_u32;
    let groups = u32::from(!bangla.is_empty()) + u32::from(!other.is_empty());
    let rows = 4 + groups;
    println!("avro-keyboard --report-menus");
    println!(
        "  layout menu: {rows} rows, height {} px, width 240 px",
        rows * row + 12,
    );
    println!(
        "    row 1            {:<40}",
        layouts.first().map_or("-", String::as_str)
    );
    if !bangla.is_empty() {
        println!(
            "    row 2            Bangla Layouts ▸ ({} entries, submenu height {} px)",
            bangla.len(),
            bangla.len() as u32 * row + 6,
        );
    }
    if !other.is_empty() {
        println!(
            "    row 3            Other Layouts ▸ ({} entries, submenu height {} px)",
            other.len(),
            other.len() as u32 * row + 6,
        );
    }
    for (name, group) in [("Bangla Layouts", &bangla), ("Other Layouts", &other)] {
        if group.is_empty() {
            continue;
        }
        println!("  {name}:");
        for entry in group {
            println!("    {entry}");
        }
    }
}

/// The page `--open-settings [page]` asked for, if the flag is present.
///
/// No page means General; a page outside the seven is clamped rather than
/// refused, because this flag only exists to open a demo window.
fn open_settings_page(args: &[String]) -> Option<i32> {
    let at = args
        .iter()
        .position(|argument| argument == "--open-settings" || argument == "--settings")?;
    let page = args
        .get(at + 1)
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or_default();
    Some(page.clamp(0, 6))
}

/// The `--layout-viewer [choice]` request, if the flag is present.
fn layout_viewer_choice(args: &[String]) -> Option<Option<String>> {
    let at = args
        .iter()
        .position(|argument| argument == "--layout-viewer")?;
    Some(
        args.get(at + 1)
            .filter(|value| !value.starts_with("--"))
            .cloned(),
    )
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(
        attributes: *const core::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> isize;
    fn GetLastError() -> u32;
    fn CloseHandle(handle: isize) -> i32;
    fn GetModuleHandleW(name: *const u16) -> isize;
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const LifecycleWndClassW) -> u16;
    fn UnregisterClassW(class_name: *const u16, instance: isize) -> i32;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        parameter: *mut core::ffi::c_void,
    ) -> isize;
    fn DefWindowProcW(window: isize, message: u32, wparam: usize, lparam: isize) -> isize;
    fn DestroyWindow(window: isize) -> i32;
    fn PostMessageW(window: isize, message: u32, wparam: usize, lparam: isize) -> i32;
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> isize;
    fn SendMessageTimeoutW(
        window: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
    fn SetConsoleCtrlHandler(
        handler: Option<unsafe extern "system" fn(u32) -> i32>,
        add: i32,
    ) -> i32;
}

#[cfg(windows)]
#[repr(C)]
struct LifecycleWndClassW {
    style: u32,
    wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
    cls_extra: i32,
    wnd_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    background: isize,
    menu_name: *const u16,
    class_name: *const u16,
}

#[cfg(windows)]
static TSF_CLEANUP_LOCK: Mutex<()> = Mutex::new(());
#[cfg(windows)]
static TSF_CLEANED: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static LIFECYCLE_HWND: AtomicIsize = AtomicIsize::new(0);

#[cfg(windows)]
const LIFECYCLE_EXIT_MESSAGE: u32 = 0x8000 + 0x20;
#[cfg(windows)]
const LIFECYCLE_CLASS_NAME: &str = "AvroKeyboardLifecycleWindow";
#[cfg(windows)]
const LIFECYCLE_COPYDATA_MESSAGE: u32 = 0x004A;
#[cfg(windows)]
const SMTO_ABORTIFHUNG: u32 = 0x0002;

/// The cross-process payload of a forwarded `--settings` / `--layout-viewer`
/// request. Mirrors Win32 `COPYDATASTRUCT`.
#[cfg(windows)]
#[repr(C)]
struct CopyDataStruct {
    kind: usize,
    bytes: u32,
    data: *const core::ffi::c_void,
}

#[cfg(windows)]
struct SingleInstanceGuard {
    handle: isize,
    already_running: bool,
}

#[cfg(windows)]
impl SingleInstanceGuard {
    fn acquire() -> Self {
        let name: Vec<u16> = "Global\\AvroKeyboardSingleInstanceMutex"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: the name is NUL-terminated for the call and the attributes
        // pointer is intentionally null for the default security descriptor.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle == 0 {
            return Self {
                handle: 0,
                already_running: false,
            };
        }
        // SAFETY: GetLastError reports the result of the CreateMutexW call.
        let already_running = unsafe { GetLastError() } == 183;
        if already_running {
            // SAFETY: the handle came from CreateMutexW and is closed once.
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Self {
                handle: 0,
                already_running: true,
            };
        }
        Self {
            handle,
            already_running: false,
        }
    }
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if self.handle != 0 {
            // SAFETY: the handle came from CreateMutexW and is closed once.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(windows)]
fn cleanup_lock() -> std::sync::MutexGuard<'static, ()> {
    TSF_CLEANUP_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(windows)]
fn cleanup_tsf_profiles() {
    let _guard = cleanup_lock();
    if TSF_CLEANED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = avro_ui::tsf_lifecycle::switch_to_native_us_keyboard();
    let _ = avro_ui::tsf_lifecycle::unregister_all_avro_profiles();
}

#[cfg(windows)]
fn restore_tsf_profiles_after_cancelled_shutdown() {
    let _guard = cleanup_lock();
    TSF_CLEANED.store(false, Ordering::SeqCst);
    let config = avro_ui::topbar::settings_file()
        .as_deref()
        .map(avro_ui::settings_file::load)
        .unwrap_or_default();
    let _ = avro_ui::tsf_lifecycle::reconcile_for_preference(
        config.engine_preference(),
        &config.enabled_profiles,
    );
}

#[cfg(windows)]
unsafe extern "system" fn lifecycle_window_proc(
    window: isize,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    match message {
        // 0x0011 WM_QUERYENDSESSION, 0x0016 WM_ENDSESSION.
        0x0011 => {
            cleanup_tsf_profiles();
            1
        }
        0x0016 => {
            if wparam != 0 {
                cleanup_tsf_profiles();
                let _ = slint::quit_event_loop();
            } else {
                restore_tsf_profiles_after_cancelled_shutdown();
            }
            0
        }
        LIFECYCLE_EXIT_MESSAGE => {
            cleanup_tsf_profiles();
            let _ = slint::quit_event_loop();
            0
        }
        LIFECYCLE_COPYDATA_MESSAGE => {
            if lparam != 0 {
                // SAFETY: WM_COPYDATA carries a live COPYDATASTRUCT whose
                // payload is valid for the duration of this synchronous call.
                // The bytes are copied into a Rust string on this thread before
                // returning, as the sender's buffer is freed immediately after.
                let data = unsafe { &*(lparam as *const CopyDataStruct) };
                if data.bytes <= 4096 && (data.bytes == 0 || !data.data.is_null()) {
                    let bytes = if data.bytes == 0 {
                        &[][..]
                    } else {
                        // SAFETY: checked non-null and bounded above.
                        unsafe {
                            std::slice::from_raw_parts(data.data.cast::<u8>(), data.bytes as usize)
                        }
                    };
                    if let Some(command) = decode_forwarded_command(data.kind, bytes) {
                        queue_forwarded_command(command);
                    }
                }
            }
            1
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

#[cfg(windows)]
unsafe extern "system" fn console_ctrl_handler(ctrl_type: u32) -> i32 {
    match ctrl_type {
        // CTRL_C_EVENT, CTRL_BREAK_EVENT.
        0 | 1 => {
            let window = LIFECYCLE_HWND.load(Ordering::SeqCst);
            if window != 0 && unsafe { PostMessageW(window, LIFECYCLE_EXIT_MESSAGE, 0, 0) } != 0 {
                return 1;
            }
            cleanup_tsf_profiles();
            let _ = slint::quit_event_loop();
            1
        }
        // CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT.
        _ => {
            cleanup_tsf_profiles();
            let _ = slint::quit_event_loop();
            1
        }
    }
}

#[cfg(windows)]
struct LifecycleGuard {
    window: isize,
    handler_installed: bool,
}

#[cfg(windows)]
impl LifecycleGuard {
    fn install() -> Self {
        let class_name: Vec<u16> = LIFECYCLE_CLASS_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let window_name: Vec<u16> = "Avro Keyboard Lifecycle"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: a null name asks for this executable's module handle.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let class = LifecycleWndClassW {
            style: 0,
            wnd_proc: Some(lifecycle_window_proc),
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon: 0,
            cursor: 0,
            background: 0,
            menu_name: std::ptr::null(),
            class_name: class_name.as_ptr(),
        };
        // SAFETY: the class structure and its string are live for the call.
        let registered = unsafe { RegisterClassW(&raw const class) };
        let window = if registered != 0 {
            // WS_OVERLAPPEDWINDOW, never shown: a top-level window receives
            // WM_QUERYENDSESSION / WM_ENDSESSION broadcasts.
            const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
            // SAFETY: the class is registered and the strings are live.
            unsafe {
                CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    window_name.as_ptr(),
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    instance,
                    std::ptr::null_mut(),
                )
            }
        } else {
            0
        };
        if window != 0 {
            LIFECYCLE_HWND.store(window, Ordering::SeqCst);
        }
        // SAFETY: the handler is a plain function with the documented
        // signature and remains valid for the process lifetime.
        let handler_installed =
            unsafe { SetConsoleCtrlHandler(Some(console_ctrl_handler), 1) } != 0;
        Self {
            window,
            handler_installed,
        }
    }
}

#[cfg(windows)]
impl Drop for LifecycleGuard {
    fn drop(&mut self) {
        if self.handler_installed {
            // SAFETY: unregistering the handler installed in `install`.
            unsafe {
                let _ = SetConsoleCtrlHandler(Some(console_ctrl_handler), 0);
            }
        }
        cleanup_tsf_profiles();
        if self.window != 0 {
            LIFECYCLE_HWND.store(0, Ordering::SeqCst);
            // SAFETY: the window came from CreateWindowExW and is destroyed
            // once after its message loop has ended.
            unsafe {
                let _ = DestroyWindow(self.window);
                let class_name: Vec<u16> = LIFECYCLE_CLASS_NAME
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let instance = GetModuleHandleW(std::ptr::null());
                let _ = UnregisterClassW(class_name.as_ptr(), instance);
            }
        }
    }
}
