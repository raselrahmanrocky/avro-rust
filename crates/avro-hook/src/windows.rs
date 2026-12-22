//! Windows runtime for the low-level keyboard hook backend.
//!
//! A `WH_KEYBOARD_LL` hook receives every keyboard event before the focused
//! application sees it. The handler translates non-injected keys through the
//! same [`Session`] the TSF shell uses, injects the resulting edit with
//! `SendInput` (`VK_BACK` down/up pairs followed by `KEYEVENTF_UNICODE`
//! down/up pairs, all stamped with [`INJECTED_TAG`]), and swallows the
//! original key so the host never sees it twice.
//!
//! Arbitration follows [`crate::arbitration::decide`]: in auto mode the hook
//! yields whenever the focused process has the Avro TSF DLL loaded, and falls
//! back to the hook for windows where TSF is absent (elevated apps, consoles,
//! or a system without the TSF registration). Configured global hotkeys and
//! modified shortcuts are always passed through.

use std::mem::size_of;
use std::sync::{Arc, Mutex, OnceLock};

use avro_core::dispatch::{KeyboardMode, PHONETIC_LAYOUT_ID};
use avro_core::layout::{Layout, LayoutId};
use avro_core::{Modifiers, Session};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetKeyboardState, INPUT, INPUT_0,
    INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
    ToUnicodeEx, VIRTUAL_KEY, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GUITHREADINFO, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo,
    GetWindowRect, GetWindowThreadProcessId, HHOOK, KBDLLHOOKSTRUCT, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::PCWSTR;

use crate::arbitration::{self, Decision, Environment};
use crate::key::{self, HookKey, INJECTED_TAG, KeyboardState};
use crate::plan::{Command, plan};
use crate::store::HookStore;

/// The TSF DLL module name as it appears in a process's module list.
const TSF_MODULE_NAME: &str = "avro_tsf.dll";

/// The TSF class id registered under `HKCU\Software\Classes\CLSID`.
const TSF_CLSID: &str = "{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}";

/// A screen-space caret or fallback position in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    /// Left edge.
    pub left: i32,
    /// Top edge.
    pub top: i32,
    /// Right edge.
    pub right: i32,
    /// Bottom edge.
    pub bottom: i32,
}

struct Runtime {
    store: Arc<HookStore>,
    session: Session,
    swallow_up: Option<u32>,
    last_hwnd: isize,
    last_env: Environment,
}

fn mode_from_bangla(is_bangla: bool) -> KeyboardMode {
    if is_bangla {
        KeyboardMode::Bangla
    } else {
        KeyboardMode::SysDefault
    }
}

impl Runtime {
    fn new(store: Arc<HookStore>) -> Self {
        let mut session = Session::new(Layout::new(
            LayoutId::from(PHONETIC_LAYOUT_ID),
            "Avro Phonetic",
        ))
        .expect("the phonetic layout is always valid");
        store.apply_to(&mut session);
        session.set_keyboard_mode(mode_from_bangla(avro_ipc::keyboard_mode_or_bangla()));
        Self {
            store,
            session,
            swallow_up: None,
            last_hwnd: 0,
            last_env: Environment {
                tsf_supported: false,
                tsf_focused: false,
                hook_available: true,
            },
        }
    }

    fn reload_if_needed(&mut self) {
        if avro_ipc::changed_since(self.store.config_version()).is_some() {
            self.store.reload();
            self.store.apply_to(&mut self.session);
        }
        self.session
            .set_keyboard_mode(mode_from_bangla(avro_ipc::keyboard_mode_or_bangla()));
    }

    fn environment(&mut self) -> Environment {
        // SAFETY: no arguments; returns the foreground window or null.
        let hwnd = unsafe { GetForegroundWindow() };
        let raw = hwnd.0 as isize;
        if raw == self.last_hwnd && raw != 0 {
            return self.last_env;
        }
        let env = Environment {
            tsf_supported: tsf_registered(),
            tsf_focused: tsf_loaded_in_process(hwnd),
            hook_available: true,
        };
        self.last_hwnd = raw;
        self.last_env = env;
        env
    }

    fn handle(&mut self, hook_key: HookKey) -> HookOutcome {
        if hook_key.should_ignore() {
            return HookOutcome::Pass;
        }
        if hook_key.is_key_up() {
            if self.swallow_up == Some(hook_key.vk) {
                self.swallow_up = None;
                return HookOutcome::Swallow;
            }
            return HookOutcome::Pass;
        }
        self.reload_if_needed();

        // Modifier keys themselves always belong to the system: pressing
        // Shift or Ctrl must never be translated or swallowed.
        if is_modifier_key(hook_key.vk) {
            return HookOutcome::Pass;
        }
        let Some((bytes, state)) = read_keyboard() else {
            return HookOutcome::Pass;
        };
        let modifiers: Modifiers = state.into();
        let config = self.store.config();

        // Hotkeys and shell shortcuts are never translated, regardless of the
        // backend mode: the Top Bar owns configured hotkeys through its hook.
        if arbitration::global_hotkey_claims(&config, hook_key.vk, &modifiers)
            || arbitration::is_modified_shortcut(modifiers)
        {
            return HookOutcome::Pass;
        }

        let mode = config.general.input_backend_mode;
        let env = self.environment();
        if arbitration::decide(mode, &env) != Decision::HandleInHook {
            return HookOutcome::Pass;
        }

        if !self.session.keyboard_mode().is_bangla() {
            return HookOutcome::Pass;
        }

        let produced = produced_char(hook_key.vk, hook_key.scan, &bytes);
        let event = key::event(hook_key, produced, modifiers);
        let edit = self.session.key(event);
        let hook_plan = plan(&edit);
        if !hook_plan.replaces_text() {
            if hook_plan.pass_to_host {
                return HookOutcome::Pass;
            }
            self.swallow_up = Some(hook_key.vk);
            return HookOutcome::Swallow;
        }
        inject(&hook_plan.commands());
        if hook_plan.pass_to_host {
            HookOutcome::Pass
        } else {
            self.swallow_up = Some(hook_key.vk);
            HookOutcome::Swallow
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HookOutcome {
    Pass,
    Swallow,
}

static RUNTIME: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();

/// An installed low-level keyboard hook; unhooks on drop.
pub struct HookHandle {
    hook: HHOOK,
}

impl Drop for HookHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from SetWindowsHookExW and is removed once.
        unsafe {
            let _ = UnhookWindowsHookEx(self.hook);
        }
        if let Some(lock) = RUNTIME.get()
            && let Ok(mut guard) = lock.lock()
        {
            *guard = None;
        }
    }
}

/// Loads the profile configuration and installs the low-level keyboard hook.
///
/// Must be called on a thread that pumps messages (the Slint event loop is
/// such a thread for the Top Bar host); `WH_KEYBOARD_LL` callbacks are
/// delivered through that thread's message queue.
pub fn install() -> Option<HookHandle> {
    let store = Arc::new(HookStore::default());
    store.reload();
    install_with(store)
}

/// Installs the hook with an explicit store, which tests and embedders use.
pub fn install_with(store: Arc<HookStore>) -> Option<HookHandle> {
    let lock = RUNTIME.get_or_init(|| Mutex::new(None));
    {
        let mut guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
        *guard = Some(Runtime::new(store));
    }
    // SAFETY: the module handle is the current executable, which contains the
    // hook procedure; the hook is global (`dwthreadid == 0`).
    let module = unsafe { GetModuleHandleW(None) }.ok();
    let hinstance = module.map(|handle| windows::Win32::Foundation::HINSTANCE(handle.0));
    // SAFETY: a valid hook procedure pointer and module handle.
    let hook = match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hinstance, 0) }
    {
        Ok(hook) => hook,
        Err(_) => {
            let mut guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
            *guard = None;
            return None;
        }
    };
    Some(HookHandle { hook })
}

/// The `WH_KEYBOARD_LL` callback installed by [`install`].
unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        // SAFETY: forwarding an unprocessed callback as required by the API.
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    match handle_message(wparam.0 as u32, lparam) {
        // Returning a non-zero value stops the event from reaching further
        // hooks and the focused application.
        HookOutcome::Swallow => LRESULT(1),
        // SAFETY: forwarding the event to the remaining hook chain.
        HookOutcome::Pass => unsafe { CallNextHookEx(None, code, wparam, lparam) },
    }
}

fn handle_message(message: u32, lparam: LPARAM) -> HookOutcome {
    if !matches!(message, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP) {
        return HookOutcome::Pass;
    }
    if lparam.0 == 0 {
        return HookOutcome::Pass;
    }
    // SAFETY: Windows passes a readable KBDLLHOOKSTRUCT in lparam for
    // keyboard hook callbacks.
    let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let hook_key = HookKey {
        vk: info.vkCode,
        scan: info.scanCode,
        flags: info.flags.0,
        extra_info: info.dwExtraInfo,
    };
    // Check the ignored flags before taking the runtime lock: SendInput runs
    // while the lock is held, and ignoring its events here prevents a nested
    // callback from waiting on the same lock.
    if hook_key.should_ignore() {
        return HookOutcome::Pass;
    }
    let Some(lock) = RUNTIME.get() else {
        return HookOutcome::Pass;
    };
    let mut guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(runtime) = guard.as_mut() else {
        return HookOutcome::Pass;
    };
    runtime.handle(hook_key)
}

fn is_modifier_key(vk: u32) -> bool {
    matches!(
        vk,
        0x10 // Shift
            | 0x11 // Control
            | 0x12 // Alt
            | 0x14 // Caps Lock
            | 0x5B // Left Windows
            | 0x5C // Right Windows
            | 0xA0..=0xA5 // left/right Shift, Control, Alt
    )
}

/// The caret rectangle for placing a candidate window, with graceful
/// fallbacks.
///
/// First the focused thread's caret through `GetGUIThreadInfo`, then the mouse
/// position (as a zero-height point), then the foreground window's top-left
/// corner. Every Win32 query is allowed to fail: a candidate card must still
/// have somewhere to go.
#[must_use]
pub fn caret_rect() -> Option<ScreenRect> {
    if let Some(rect) = thread_caret() {
        return Some(rect);
    }
    if let Some(point) = mouse_point() {
        return Some(ScreenRect {
            left: point.x,
            top: point.y,
            right: point.x,
            bottom: point.y,
        });
    }
    foreground_rect()
}

fn thread_caret() -> Option<ScreenRect> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: the structure is writable and its cbSize is set.
    if unsafe { GetGUIThreadInfo(0, &mut info) }.is_err() {
        return None;
    }
    if info.hwndCaret.0.is_null() || info.rcCaret.bottom <= info.rcCaret.top {
        return None;
    }
    let mut points = [
        POINT {
            x: info.rcCaret.left,
            y: info.rcCaret.top,
        },
        POINT {
            x: info.rcCaret.right,
            y: info.rcCaret.bottom,
        },
    ];
    // SAFETY: both points are live and the handles name the caret window and
    // the screen, so the call maps client coordinates to screen coordinates.
    let _ = unsafe { MapWindowPoints(Some(info.hwndCaret), None, &mut points) };
    Some(ScreenRect {
        left: points[0].x,
        top: points[0].y,
        right: points[1].x,
        bottom: points[1].y,
    })
}

fn mouse_point() -> Option<POINT> {
    let mut point = POINT::default();
    // SAFETY: the point is writable.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(point)
}

fn foreground_rect() -> Option<ScreenRect> {
    // SAFETY: no arguments; a null result is handled below.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: the rect is writable and the window is the foreground window.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some(ScreenRect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    })
}

/// Whether the Avro TSF class is registered for the current user.
fn tsf_registered() -> bool {
    let key = format!("Software\\Classes\\CLSID\\{TSF_CLSID}\\InprocServer32");
    let wide: Vec<u16> = key.encode_utf16().chain(std::iter::once(0)).collect();
    let mut opened = HKEY::default();
    // SAFETY: the subkey is NUL-terminated and the out handle is writable.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide.as_ptr()),
            Some(0),
            KEY_READ,
            &mut opened,
        )
    };
    if status.is_ok() {
        // SAFETY: the key was opened by the call above.
        let _ = unsafe { RegCloseKey(opened) };
        true
    } else {
        false
    }
}

/// Whether the Avro TSF DLL is loaded in the process owning `hwnd`.
///
/// TSF injects the text service into every process that can host it. Checking
/// the foreground process's module list is a robust approximation of "this
/// window is served by our TSF": an elevated window or a console without the
/// DLL is exactly the case that needs the hook fallback. Access denied or a
/// failed snapshot reads as `false`, so the hook takes over safely.
fn tsf_loaded_in_process(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let mut pid = 0_u32;
    // SAFETY: the out pointer is valid and the window handle may be null.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return false;
    }
    // SAFETY: opening a process only queries its modules; failures fall back.
    let process =
        match unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) } {
            Ok(process) => process,
            Err(_) => return false,
        };
    let found = module_loaded(pid);
    // SAFETY: the process handle came from OpenProcess.
    let _ = unsafe { CloseHandle(process) };
    found
}

fn module_loaded(pid: u32) -> bool {
    // SAFETY: TH32CS_SNAPMODULE with a live pid returns a snapshot handle.
    let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) } {
        Ok(snapshot) => snapshot,
        Err(_) => return false,
    };
    let mut found = false;
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..MODULEENTRY32W::default()
    };
    // SAFETY: the entry is writable and its dwSize is set.
    if unsafe { Module32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let len = entry
                .szModule
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(entry.szModule.len());
            let name = String::from_utf16_lossy(&entry.szModule[..len]);
            if name.eq_ignore_ascii_case(TSF_MODULE_NAME) {
                found = true;
                break;
            }
            // SAFETY: the same writable entry is reused for the next module.
            if unsafe { Module32NextW(snapshot, &mut entry) }.is_err() {
                break;
            }
        }
    }
    // SAFETY: the snapshot handle came from CreateToolhelp32Snapshot.
    let _ = unsafe { CloseHandle(snapshot) };
    found
}

fn down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: reading a virtual key's state has no preconditions.
    let state = unsafe { GetAsyncKeyState(i32::from(vk.0)) };
    (state as u16 & 0x8000) != 0
}

fn read_keyboard() -> Option<([u8; 256], KeyboardState)> {
    let mut bytes = [0_u8; 256];
    // SAFETY: the array has the documented 256-byte length.
    unsafe { GetKeyboardState(&mut bytes) }.ok()?;
    // The hook runs before the key is dispatched, so the queued state can lag
    // the physical modifiers; GetAsyncKeyState reads the live key state.
    let shift = down(VK_SHIFT);
    let ctrl = down(VK_CONTROL);
    let alt = down(VK_MENU);
    let win = down(VK_LWIN) || down(VK_RWIN);
    // SAFETY: reading the toggle state of Caps Lock.
    let caps_lock = unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 0x01 != 0;
    // Keep the byte array consistent with the live state for ToUnicodeEx,
    // including the left/right variants some keyboard layouts inspect.
    let set = |bytes: &mut [u8; 256], index: usize, on: bool| {
        if on {
            bytes[index] = 0x80;
        } else {
            bytes[index] = 0;
        }
    };
    set(&mut bytes, VK_SHIFT.0 as usize, shift);
    set(&mut bytes, 0xA0, shift); // VK_LSHIFT
    set(&mut bytes, 0xA1, shift); // VK_RSHIFT
    set(&mut bytes, VK_CONTROL.0 as usize, ctrl);
    set(&mut bytes, 0xA2, ctrl); // VK_LCONTROL
    set(&mut bytes, 0xA3, ctrl); // VK_RCONTROL
    set(&mut bytes, VK_MENU.0 as usize, alt);
    set(&mut bytes, 0xA4, alt); // VK_LMENU
    set(&mut bytes, 0xA5, alt); // VK_RMENU
    bytes[VK_CAPITAL.0 as usize] = if caps_lock { 0x01 } else { 0 };
    Some((
        bytes,
        KeyboardState {
            shift,
            ctrl,
            alt,
            win,
            caps_lock,
        },
    ))
}

fn produced_char(vk: u32, scan: u32, bytes: &[u8; 256]) -> Option<char> {
    // SAFETY: zero asks for the calling thread's keyboard layout.
    let layout = unsafe { GetKeyboardLayout(0) };
    let mut buffer = [0_u16; 8];
    // SAFETY: the state array is 256 bytes and the buffer is writable.
    let count = unsafe { ToUnicodeEx(vk, scan, bytes, &mut buffer, 0, Some(layout)) };
    if count < 0 {
        // A dead key: flush its accent with Space, then press it again so the
        // user's dead-key state is unchanged for the next key.
        let mut flush = [0_u16; 8];
        // SAFETY: same buffers and a harmless key.
        let _ = unsafe { ToUnicodeEx(VK_SPACE.0.into(), scan, bytes, &mut flush, 0, Some(layout)) };
        let mut restore = [0_u16; 8];
        // SAFETY: re-arm the dead key for the following keystroke.
        let _ = unsafe { ToUnicodeEx(vk, scan, bytes, &mut restore, 0, Some(layout)) };
        return None;
    }
    if count == 0 {
        return None;
    }
    String::from_utf16_lossy(&buffer[..count as usize])
        .chars()
        .next()
}

fn inject(commands: &[Command]) {
    let inputs: Vec<INPUT> = commands.iter().map(|command| input_for(*command)).collect();
    if inputs.is_empty() {
        return;
    }
    // SAFETY: the slice owns every input and the size is the struct's.
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

fn input_for(command: Command) -> INPUT {
    match command {
        Command::BackspaceDown => virtual_input(VK_BACK.0, 0),
        Command::BackspaceUp => virtual_input(VK_BACK.0, KEYEVENTF_KEYUP.0),
        Command::UnicodeDown(unit) => unicode_input(unit, 0),
        Command::UnicodeUp(unit) => unicode_input(unit, KEYEVENTF_UNICODE.0 | KEYEVENTF_KEYUP.0),
    }
}

fn virtual_input(vk: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: INJECTED_TAG,
            },
        },
    }
}

fn unicode_input(unit: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: KEYBD_EVENT_FLAGS(KEYEVENTF_UNICODE.0 | flags),
                time: 0,
                dwExtraInfo: INJECTED_TAG,
            },
        },
    }
}
