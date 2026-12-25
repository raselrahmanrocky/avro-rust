//! The unified `Avro Keyboard.exe` entry point: Top Bar host, lazy Settings
//! dialog, Layout Viewer and TSF registration helper in one binary.
//!
//! ```text
//! cargo run -p avro-ui --features topbar,settings --bin avro-keyboard
//! cargo run -p avro-ui --features topbar,settings --bin avro-keyboard -- --settings
//! cargo run -p avro-ui --features topbar,settings --bin avro-keyboard -- --layout-viewer bijoy-layout
//! ```
//!
//! With no arguments the Top Bar host runs with the system tray and the lazy
//! "Customize Avro Keyboard" dialog. `--settings [page]` opens the dialog alone,
//! `--layout-viewer [layout]` opens the internal GDI layout preview, and
//! `--install-tsf` / `--uninstall-tsf` register or remove the text service.
//!
//! `--report-menus` prints the layout menu's geometry without opening a window,
//! which is how the numbers the `.slint` file computes can be checked on a
//! machine with no display.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::rc::Rc;
#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use avro_ui::settings::{self, SettingsWindow};
use avro_ui::topbar::AvroTopBarController;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(String::as_str);
    if first.is_some_and(|flag| flag == "--report-menus") {
        attach_cli_console();
        report_menus();
        return Ok(());
    }

    fresh_window_surfaces();

    match first {
        Some("--settings") => {
            let page = args
                .get(1)
                .and_then(|value| value.parse::<i32>().ok())
                .unwrap_or_default()
                .clamp(0, 6);
            run_settings_only(page)?;
            return Ok(());
        }
        Some("--layout-viewer") => {
            avro_ui::layout_viewer::run(args.get(1).map(String::as_str))
                .map_err(std::io::Error::other)?;
            return Ok(());
        }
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

    run_host(&args).map_err(Into::into)
}

/// The Top Bar host: one bar window, tray icon, hook and lazy Settings dialog.
fn run_host(args: &[String]) -> Result<(), slint::PlatformError> {
    #[cfg(windows)]
    let instance = SingleInstanceGuard::acquire();
    #[cfg(windows)]
    if instance.already_running {
        return Ok(());
    }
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

    // Register only the language-bar profiles the user enabled. The same
    // pass removes profiles left behind by an earlier crash.
    let _ = avro_ui::tsf_lifecycle::reconcile_profiles(&startup.enabled_profiles);

    // The low-level hook is the fallback input backend (and the only backend in
    // "Low-Level Hook only" mode). It reloads the config file whenever a newer
    // version is published through IPC, so Apply in the dialog reaches it
    // without a restart. The hook cannot draw a window itself, so its candidate
    // popup host is installed first; both live on the UI thread.
    // Settings index 1 is TSF-only, where the hook popup can never be shown.
    #[cfg(windows)]
    let prewarm_hook_candidates = startup.input_backend_mode != 1;
    #[cfg(windows)]
    let hook_candidates = avro_ui::hook_candidates::install(prewarm_hook_candidates);
    #[cfg(windows)]
    let hook = avro_hook::windows::install();

    // The Settings window is not created here. The shell creates it on demand
    // when a menu or hotkey asks for it, and frees it again after closing.
    let shell = avro_ui::shell::Shell::new(&controller, path.clone())?;

    // `--open-settings [page]` opens the Settings dialog at startup.
    if let Some(page) = open_settings_page(args) {
        shell.open_settings(page)?;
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
    drop(hook);
    #[cfg(windows)]
    drop(hook_candidates);
    drop(shell);
    #[cfg(windows)]
    drop(instance);
    result
}

/// The Settings dialog on its own, for `Avro Keyboard.exe --settings [page]`.
fn run_settings_only(page: i32) -> Result<(), Box<dyn std::error::Error>> {
    let window = SettingsWindow::new()?;
    window.set_native_chrome(true);
    let path = avro_ui::topbar::settings_file();
    if let Some(path) = &path {
        settings::load(&window, path);
    }
    window.set_active_tab(page);
    settings::bind_settings_with_close(
        &window,
        path,
        |options| {
            avro_ui::system_settings::apply(&options);
        },
        || {
            let _ = slint::quit_event_loop();
        },
    );
    settings::show(&window)?;
    slint::run_event_loop_until_quit()?;
    drop(window);
    Ok(())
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
        .position(|argument| argument == "--open-settings")?;
    let page = args
        .get(at + 1)
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or_default();
    Some(page.clamp(0, 6))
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
        .unwrap_or_default()
        .enabled_profiles;
    let _ = avro_ui::tsf_lifecycle::reconcile_profiles(&config);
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
