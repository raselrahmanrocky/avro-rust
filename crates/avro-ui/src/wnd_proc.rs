//! The window procedure that owns a native menu, and the runnable demo.
//!
//! `TrackPopupMenuEx` sends every menu notification to the window that owns the
//! menu, so a menu built by [`crate::native_menu`] needs a window whose
//! `WndProc` understands `WM_MENURBUTTONUP`. That window is this module.
//!
//! Two windows are provided:
//!
//! * [`MenuHost`] is a hidden owner window. The Top Bar creates one when it
//!   wants native menus without subclassing the Slint window; the menu still
//!   appears at the screen position it is given, so it hangs under the bar even
//!   though the owner window is invisible.
//! * [`run_demo`] is a visible window with a clickable panel and an icon strip.
//!   It installs the same procedure, so the demo exercises exactly the code the
//!   bar will run.
//!
//! `WM_MENURBUTTONUP` is answered by
//! [`crate::native_menu::on_menu_right_button`], which is the only place that
//! knows what a right-clicked encoding row means. The procedure forwards the item
//! index (`wParam`) and the menu handle (`lParam`) unchanged.
//!
//! # Ownership
//!
//! A demo window owns exactly one `Box<DemoState>`. Its pointer is stored in
//! `GWLP_USERDATA`, which is the only place it is read from, and it is turned
//! back into a `Box` exactly once, in `WM_DESTROY`, after the window is gone.
//! Nothing else frees it, and the hidden host window stores no pointer at all
//! (`GWLP_USERDATA` stays zero), which is how the procedure tells the two apart.

use crate::native_menu::{MenuChoice, MenuState};

/// The window procedure that owns the menu.
///
/// It is installed on both the hidden host and the demo window. The case that
/// matters is `WM_MENURBUTTONUP`: `wParam` is the zero-based item index and
/// `lParam` is the `HMENU` the item belongs to. Both are forwarded unchanged to
/// [`crate::native_menu::on_menu_right_button`], which is the only place that
/// decides whether the right click was on an encoding row.
#[cfg(windows)]
unsafe extern "system" fn window_proc(
    hwnd: windows::Win32::Foundation::HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    // SAFETY: Windows calls this with a live window and message; the body only
    // forwards to the implementation, which documents each Win32 call it makes.
    unsafe { imp::window_proc(hwnd, message, wparam, lparam) }
}

/// The window class of the hidden menu owner.
const CLASS_HOST: &str = "AvroNativeMenuHost";

/// The window class of the visible demo.
const CLASS_DEMO: &str = "AvroNativeMenuDemo";

/// The demo window's caption.
pub const DEMO_TITLE: &str = "Avro native menu demo";

/// A hidden window that owns native menus.
///
/// Dropping it destroys the window. Create it once on the thread that shows the
/// menus: Windows delivers menu notifications to the thread that created the
/// owner window, and `WM_MENURBUTTONUP` arrives synchronously inside the popup
/// loop.
///
/// ```text
/// let host = MenuHost::create().expect("a desktop session");
/// if let Some(choice) = host.show_tools_menu(x, y, &state) {
///     // `choice.action` is what the bar applies.
/// }
/// ```
pub struct MenuHost {
    hwnd: isize,
}

impl MenuHost {
    /// Creates the hidden owner window on the current thread.
    ///
    /// Returns `None` when the window class or the window cannot be created,
    /// which is what a session without a desktop answers.
    #[must_use]
    pub fn create() -> Option<Self> {
        imp::create_host()
    }

    /// The owner window's handle, the value `TrackPopupMenuEx` takes.
    #[must_use]
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// Shows the Tools menu at a screen position on this host.
    ///
    /// This is the call the Top Bar makes once its gear button is clicked: `x`
    /// and `y` are the button's bottom-left corner in screen coordinates, and the
    /// return value is the row the user chose, or `None` when they dismissed it.
    #[must_use]
    pub fn show_tools_menu(&self, x: i32, y: i32, state: &MenuState) -> Option<MenuChoice> {
        crate::native_menu::show_tools_menu(self.hwnd, x, y, state)
    }

    /// Shows the Tools menu at the pointer instead of a given corner.
    #[must_use]
    pub fn show_tools_menu_at_pointer(&self, state: &MenuState) -> Option<MenuChoice> {
        let (x, y) = imp::cursor_position();
        self.show_tools_menu(x, y, state)
    }
}

impl Drop for MenuHost {
    fn drop(&mut self) {
        imp::destroy_window(self.hwnd);
    }
}

/// Runs the visible demo window until it is closed.
///
/// The window explains what to click and then reports the choice it received. A
/// left click in the panel or a right click anywhere opens the Tools menu; a
/// right click on an encoding row opens that encoding's context menu while the
/// encoding menu is still visible, which is the `TPM_RECURSE` path this demo
/// exists to check. The icon strip composites the same `hbmpItem` bitmaps over a
/// checkerboard with `AlphaBlend`, so a broken premultiplied-alpha conversion is
/// visible on screen rather than only in a unit test.
///
/// # Errors
///
/// An I/O error when the window class or window cannot be created, so a caller
/// sees why nothing appeared instead of a silent exit.
pub fn run_demo() -> std::io::Result<()> {
    imp::run_demo()
}

#[cfg(windows)]
mod imp {
    //! The Win32 calls: window classes, the procedure, and painting.

    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    use windows::Win32::Foundation::{
        COLORREF, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT,
        POINT, RECT, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, AlphaBlend, BLENDFUNCTION, BeginPaint, CLIP_DEFAULT_PRECIS,
        ClientToScreen, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
        DEFAULT_PITCH, DEFAULT_QUALITY, DT_LEFT, DT_SINGLELINE, DT_TOP, DT_WORDBREAK, DeleteDC,
        DeleteObject, DrawTextW, EndPaint, FF_DONTCARE, FW_BOLD, FW_NORMAL, FillRect, HDC, HFONT,
        HGDIOBJ, InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SelectObject, SetBkMode,
        SetTextColor, TRANSPARENT, UpdateWindow,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GWLP_USERDATA, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW, IDC_ARROW,
        LoadCursorW, MSG, PostQuitMessage, RegisterClassW, SW_SHOW, SetForegroundWindow,
        SetWindowLongPtrW, ShowWindow, TranslateMessage, WM_CLOSE, WM_DESTROY, WM_DRAWITEM,
        WM_ENTERMENULOOP, WM_ERASEBKGND, WM_EXITMENULOOP, WM_KEYDOWN, WM_LBUTTONUP, WM_MEASUREITEM,
        WM_MENURBUTTONUP, WM_PAINT, WM_RBUTTONUP, WM_SIZE, WNDCLASS_STYLES, WNDCLASSW,
        WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
    };
    use windows::core::PCWSTR;

    use crate::icon_loader::MenuBitmaps;
    use crate::native_menu::{self, MenuChoice, MenuState};

    use super::{CLASS_DEMO, CLASS_HOST, DEMO_TITLE};

    /// The demo's text inset from its client edge.
    const INSET: i32 = 20;

    /// The size of one icon cell in the preview strip.
    const PREVIEW_CELL: i32 = 26;

    /// The icons the preview strip shows, in order.
    const PREVIEW_ICONS: [&str; 8] = [
        "context-edit.svg",
        "context-import.svg",
        "context-delete.svg",
        "ansi-v1.png",
        "ansi-v5.png",
        "converter.ico",
        "layout-editor.png",
        "spell-checker.png",
    ];

    /// Body text colour (`0x00BBGGRR`).
    const TEXT_COLOUR: COLORREF = COLORREF(0x0020_2020);

    /// Heading colour (`0x00BBGGRR`), a deep blue.
    const HEADING_COLOUR: COLORREF = COLORREF(0x00A0_4010);

    /// The demo's per-window state.
    ///
    /// Owned by exactly one `Box`, whose pointer lives in `GWLP_USERDATA`.
    struct DemoState {
        /// The options the menu is built from.
        state: MenuState,
        /// The most recent choice, shown after both menus close.
        last: Option<MenuChoice>,
        /// The bitmaps the preview strip blends, deleted when this drops.
        ///
        /// It is never read: the field exists so the GDI objects outlive the
        /// window's painting, and its `Drop` is what deletes them. Removing it
        /// would leak every preview bitmap.
        #[allow(
            dead_code,
            reason = "owned for its Drop; keeps preview GDI objects alive"
        )]
        preview: MenuBitmaps,
        /// The preview bitmaps, in `PREVIEW_ICONS` order.
        preview_icons: Vec<isize>,
        /// The heading font.
        font_heading: HFONT,
        /// The body font.
        font_body: HFONT,
        /// The icon cell size the preview was rasterised at.
        preview_size: u32,
    }

    impl DemoState {
        /// Builds the state for a new demo window.
        fn new(hwnd: HWND) -> Self {
            let preview_size = crate::native_menu::icon_size(hwnd.0 as isize);
            let mut preview = MenuBitmaps::new();
            let preview_icons = PREVIEW_ICONS
                .iter()
                .filter_map(|name| preview.load_asset(name, preview_size))
                .collect();
            Self {
                state: MenuState::default(),
                last: None,
                preview,
                preview_icons,
                font_heading: create_font(-22, FW_BOLD.0 as i32, "Segoe UI"),
                font_body: create_font(-16, FW_NORMAL.0 as i32, "Segoe UI"),
                preview_size,
            }
        }

        /// Releases the fonts; the preview bitmaps are released by their own Drop.
        fn release(&mut self) {
            for font in [self.font_heading, self.font_body] {
                if !font.is_invalid() {
                    // SAFETY: the font was created by this state and is not
                    // selected into a device context here.
                    unsafe {
                        let _ = DeleteObject(HGDIOBJ::from(font));
                    }
                }
            }
            self.font_heading = HFONT::default();
            self.font_body = HFONT::default();
        }
    }

    fn window(hwnd: isize) -> HWND {
        HWND(hwnd as *mut core::ffi::c_void)
    }

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// Creates a `CreateFontW` handle with the demo's fixed settings.
    fn create_font(height: i32, weight: i32, face: &str) -> HFONT {
        let mut name = wide(face);
        // SAFETY: `name` is NUL-terminated and outlives the call.
        unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                DEFAULT_QUALITY,
                u32::from(DEFAULT_PITCH.0 | FF_DONTCARE.0),
                PCWSTR(name.as_mut_ptr()),
            )
        }
    }

    /// The pointer's screen position.
    pub(super) fn cursor_position() -> (i32, i32) {
        let mut point = POINT::default();
        // SAFETY: `point` is a writable out-structure.
        let _ = unsafe { GetCursorPos(&mut point) };
        (point.x, point.y)
    }

    /// Registers one of the two window classes, tolerating a repeat call.
    fn register_class(class_name: &str, visible: bool) -> bool {
        let name = wide(class_name);
        let instance = match unsafe { GetModuleHandleW(None) } {
            Ok(instance) => instance,
            Err(_) => return false,
        };
        // SAFETY: `IDC_ARROW` is a stock cursor name.
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        let class = WNDCLASSW {
            style: if visible {
                CS_HREDRAW | CS_VREDRAW
            } else {
                WNDCLASS_STYLES(0)
            },
            lpfnWndProc: Some(super::window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: HINSTANCE(instance.0),
            hIcon: Default::default(),
            hCursor: cursor,
            // `NULL`: the demo paints its whole client area in `WM_PAINT`.
            hbrBackground: Default::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(name.as_ptr()),
        };
        // SAFETY: `class` and its class-name buffer outlive the call.
        let atom = unsafe { RegisterClassW(&raw const class) };
        if atom != 0 {
            return true;
        }
        // SAFETY: `GetLastError` takes no arguments.
        let error = unsafe { GetLastError() };
        error == ERROR_CLASS_ALREADY_EXISTS
    }

    /// Creates the hidden owner window.
    pub(super) fn create_host() -> Option<super::MenuHost> {
        if !register_class(CLASS_HOST, false) {
            return None;
        }
        let class_name = wide(CLASS_HOST);
        let title = wide("Avro native menu owner");
        let instance = unsafe { GetModuleHandleW(None) }.ok()?;
        // SAFETY: the class is registered and every argument is valid.
        let created = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(HINSTANCE(instance.0)),
                None,
            )
        };
        let hwnd = created.ok()?;
        Some(super::MenuHost {
            hwnd: hwnd.0 as isize,
        })
    }

    /// Destroys a window that is still alive.
    pub(super) fn destroy_window(hwnd: isize) {
        if hwnd != 0 {
            // SAFETY: `hwnd` was created by this module and is destroyed once.
            let _ = unsafe { DestroyWindow(window(hwnd)) };
        }
    }

    /// Creates the visible demo window and pumps its messages.
    pub(super) fn run_demo() -> std::io::Result<()> {
        if !register_class(CLASS_DEMO, true) {
            return Err(std::io::Error::other(
                "the demo window class is not registered",
            ));
        }
        let class_name = wide(CLASS_DEMO);
        let title = wide(DEMO_TITLE);
        let instance = unsafe { GetModuleHandleW(None) }
            .map_err(|error| std::io::Error::other(format!("no module handle: {error}")))?;
        // SAFETY: the class is registered and every argument is valid.
        let created = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                140,
                120,
                700,
                470,
                None,
                None,
                Some(HINSTANCE(instance.0)),
                None,
            )
        };
        let hwnd =
            created.map_err(|error| std::io::Error::other(format!("no demo window: {error}")))?;

        let state = Box::into_raw(Box::new(DemoState::new(hwnd)));
        // SAFETY: the window is live; the pointer is owned by this window from
        // here and released in `WM_DESTROY`.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = UpdateWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        message_loop()
    }

    /// Pumps messages until `WM_QUIT`.
    fn message_loop() -> std::io::Result<()> {
        let mut message = MSG::default();
        loop {
            // SAFETY: `message` is a writable out-structure in this thread.
            let status = unsafe { GetMessageW(&mut message, None, 0, 0) };
            if status.0 == -1 {
                return Err(std::io::Error::last_os_error());
            }
            if status.0 == 0 {
                return Ok(());
            }
            // SAFETY: `message` was filled by `GetMessageW`.
            unsafe {
                let _ = TranslateMessage(&message);
                let _ = DispatchMessageW(&message);
            }
        }
    }

    /// The demo's state, if this window owns one.
    ///
    /// A zero `GWLP_USERDATA` is the hidden host: it never stores a pointer, so
    /// it never frees one.
    fn demo_state(hwnd: HWND) -> Option<*mut DemoState> {
        // SAFETY: `GWLP_USERDATA` is set only to the `Box` this window owns.
        let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
        if raw == 0 {
            None
        } else {
            Some(raw as *mut DemoState)
        }
    }

    /// Draws text with `font` inside `rect`.
    fn draw_text(
        dc: HDC,
        text: &str,
        rect: &mut RECT,
        font: HFONT,
        colour: COLORREF,
        format: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
    ) {
        if text.is_empty() {
            return;
        }
        let mut units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the DC is live, `units` and `rect` are valid for the call, and
        // `font` was created by this module.
        unsafe {
            let previous = if font.is_invalid() {
                HGDIOBJ::default()
            } else {
                SelectObject(dc, HGDIOBJ::from(font))
            };
            let _ = SetTextColor(dc, colour);
            let _ = DrawTextW(dc, &mut units, rect, format);
            if !previous.is_invalid() {
                let _ = SelectObject(dc, previous);
            }
        }
    }

    /// Paints the checkerboard, the instructions and the icon strip.
    fn paint(hwnd: HWND) {
        let mut client = RECT::default();
        // SAFETY: `client` is a writable out-structure.
        if unsafe { GetClientRect(hwnd, &mut client) }.is_err() {
            return;
        }
        let mut paint = PAINTSTRUCT::default();
        // SAFETY: `paint` is a live out-structure that outlives `EndPaint`.
        let dc = unsafe { BeginPaint(hwnd, &mut paint) };
        if dc.is_invalid() {
            return;
        }

        // SAFETY: the DC came from `BeginPaint` and is released by `EndPaint` at
        // the end of this function.
        unsafe {
            let _ = SetBkMode(dc, TRANSPARENT);
        }

        let state = demo_state(hwnd);
        // SAFETY: the pointer belongs to this window and lives until `WM_DESTROY`.
        let demo = state.map(|pointer| unsafe { &*pointer });

        // SAFETY: a solid brush is created and deleted within this block.
        unsafe {
            let light = CreateSolidBrush(COLORREF(0x00F6_F6F6));
            let dark = CreateSolidBrush(COLORREF(0x00DC_DCDC));
            let _ = FillRect(dc, &raw const client, light);
            let _ = DeleteObject(HGDIOBJ::from(light));
            let _ = DeleteObject(HGDIOBJ::from(dark));
        }

        let heading_font = demo.map_or(HFONT::default(), |demo| demo.font_heading);
        let body_font = demo.map_or(HFONT::default(), |demo| demo.font_body);

        let mut heading = RECT {
            left: INSET,
            top: INSET,
            right: client.right - INSET,
            bottom: INSET + 30,
        };
        draw_text(
            dc,
            DEMO_TITLE,
            &mut heading,
            heading_font,
            HEADING_COLOUR,
            DT_LEFT | DT_TOP | DT_SINGLELINE,
        );

        let mut body = RECT {
            left: INSET,
            top: INSET + 44,
            right: client.right - INSET,
            bottom: client.bottom - INSET,
        };
        draw_text(
            dc,
            &body_text(demo),
            &mut body,
            body_font,
            TEXT_COLOUR,
            DT_LEFT | DT_TOP | DT_WORDBREAK,
        );

        if let Some(demo) = demo {
            paint_preview(dc, demo, INSET, client.bottom - 120);
        }

        // SAFETY: `dc` and `paint` are the pair from `BeginPaint`.
        unsafe {
            let _ = EndPaint(hwnd, &paint);
        }
    }

    /// Draws the icon strip over a checkerboard with `AlphaBlend`.
    ///
    /// The bitmaps come from the same [`MenuBitmaps`] registry the menu uses, so
    /// this is the preview of exactly the pixels Windows will draw in the menu. A
    /// wrong byte order or a missing alpha channel shows up at once as a boxed or
    /// wrongly coloured icon.
    fn paint_preview(dc: HDC, demo: &DemoState, x: i32, y: i32) {
        let count = i32::try_from(demo.preview_icons.len()).unwrap_or(0);
        if count == 0 {
            return;
        }
        let strip = RECT {
            left: x,
            top: y,
            right: x + count * PREVIEW_CELL + 8,
            bottom: y + PREVIEW_CELL + 8,
        };
        // SAFETY: brushes are created and deleted within this block.
        unsafe {
            let light = CreateSolidBrush(COLORREF(0x00FF_FFFF));
            let dark = CreateSolidBrush(COLORREF(0x00D0_D0D0));
            let _ = FillRect(dc, &raw const strip, light);
            // The checkerboard makes partial alpha visible: an opaque black or
            // white box would mean the conversion lost the alpha channel.
            let mut cell_y = strip.top + 4;
            let mut row = 0;
            while cell_y < strip.bottom - 4 {
                let mut cell_x = strip.left + 4;
                let mut column = 0;
                while cell_x < strip.right - 4 {
                    let brush = if (row + column) % 2 == 0 { light } else { dark };
                    let square = RECT {
                        left: cell_x,
                        top: cell_y,
                        right: cell_x + 8,
                        bottom: cell_y + 8,
                    };
                    let _ = FillRect(dc, &raw const square, brush);
                    cell_x += 8;
                    column += 1;
                }
                cell_y += 8;
                row += 1;
            }
            let _ = DeleteObject(HGDIOBJ::from(light));
            let _ = DeleteObject(HGDIOBJ::from(dark));
        }

        // SAFETY: the memory DC is created and deleted here.
        let memory = unsafe { CreateCompatibleDC(Some(dc)) };
        if memory.is_invalid() {
            return;
        }
        let edge = i32::try_from(demo.preview_size).unwrap_or(16);
        for (index, bitmap) in demo.preview_icons.iter().enumerate() {
            if *bitmap == 0 {
                continue;
            }
            let left = x + 4 + i32::try_from(index).unwrap_or(0) * PREVIEW_CELL + 5;
            // SAFETY: the bitmap belongs to the demo's registry and the DC is a
            // memory DC this function owns; the old object is restored after.
            unsafe {
                let old = SelectObject(memory, HGDIOBJ(*bitmap as *mut core::ffi::c_void));
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = AlphaBlend(dc, left, y + 9, edge, edge, memory, 0, 0, edge, edge, blend);
                let _ = SelectObject(memory, old);
            }
        }
        // SAFETY: `memory` was created by `CreateCompatibleDC`.
        unsafe {
            let _ = DeleteDC(memory);
        }
    }

    /// The instructions and the last choice, as one paragraph.
    fn body_text(demo: Option<&DemoState>) -> String {
        let mut text = String::from(
            "Click this panel, or right click anywhere, to open the Tools menu.\r\n\
             Then hover \"Select ANSI Encoding\" and RIGHT click V1 ... V7 to open \
             that encoding's context menu.\r\n\
             The encoding menu stays visible underneath while it is up (TPM_RECURSE).\r\n\
             The strip below blends the menu's own icon bitmaps over a checkerboard.\r\n\r\n",
        );
        let Some(demo) = demo else {
            return text;
        };
        match &demo.last {
            Some(choice) => {
                text.push_str(&format!("Last choice: {}\r\n", choice.label));
                if let Some(target) = &choice.target {
                    text.push_str(&format!("Encoding: {target}\r\n"));
                }
                text.push_str(&format!("Action: {:?}\r\n", choice.action));
            }
            None => text.push_str("No menu choice yet.\r\n"),
        }
        text.push_str(&format!(
            "Checked encoding: {}\r\n",
            demo.state.checked_label().unwrap_or_default()
        ));
        text
    }

    /// Opens the Tools menu at `(x, y)`, records the choice and repaints.
    fn show_menu(hwnd: HWND, x: i32, y: i32) {
        let Some(pointer) = demo_state(hwnd) else {
            return;
        };
        // SAFETY: the pointer belongs to this window and stays alive across the
        // blocking popup loop, which runs on this same thread.
        let demo = unsafe { &mut *pointer };
        if let Some(choice) = native_menu::show_tools_menu(hwnd.0 as isize, x, y, &demo.state) {
            // The same value a shell receives; applying it here keeps the demo's
            // check marks honest between openings.
            match choice.action {
                native_menu::Action::SelectEncoding(index) => demo.state.checked_encoding = index,
                native_menu::Action::ToggleIgnoreCapsLock => {
                    demo.state.ignore_capslock = !demo.state.ignore_capslock;
                }
                native_menu::Action::OutputUnicode => demo.state.output_unicode = true,
                native_menu::Action::OutputAnsi => demo.state.output_unicode = false,
                _ => {}
            }
            demo.last = Some(choice);
        }
        // SAFETY: the window is live; a `None` rectangle repaints everything.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, true) };
    }

    /// The shared window procedure.
    pub(super) unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_ENTERMENULOOP => {
                // The popup takes over the pointer for the modal loop; drop any
                // capture the clicked bar control still holds.
                let _ = unsafe { ReleaseCapture() };
            }
            WM_EXITMENULOOP => {
                let _ = unsafe { ReleaseCapture() };
                // Ask the Top Bar to repaint the row now that the popup is gone,
                // so no stale pressed or hover plate remains underneath it.
                #[cfg(feature = "topbar")]
                crate::topbar_transparency::invalidate_bar();
            }
            WM_MENURBUTTONUP => {
                // `wParam` is the zero-based item index and `lParam` the `HMENU`
                // that owns it. Only the encoding submenu answers.
                if native_menu::on_menu_right_button(hwnd.0 as isize, lparam.0, wparam.0) {
                    return LRESULT(0);
                }
            }
            WM_MEASUREITEM => {
                if native_menu::on_measure_item(lparam.0) {
                    return LRESULT(1);
                }
            }
            WM_DRAWITEM => {
                if native_menu::on_draw_item(lparam.0) {
                    return LRESULT(1);
                }
            }
            WM_PAINT => paint(hwnd),
            WM_ERASEBKGND => return LRESULT(1),
            WM_SIZE => {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, true) };
            }
            WM_LBUTTONUP => {
                let mut client = RECT::default();
                if unsafe { GetClientRect(hwnd, &mut client) }.is_ok() {
                    let mut point = POINT {
                        x: client.left + 30,
                        y: client.bottom - 30,
                    };
                    // SAFETY: `point` is a live value and `hwnd` is live.
                    let _ = unsafe { ClientToScreen(hwnd, &mut point) };
                    let _ = unsafe { SetForegroundWindow(hwnd) };
                    show_menu(hwnd, point.x, point.y);
                }
            }
            WM_RBUTTONUP => {
                let (x, y) = cursor_position();
                let _ = unsafe { SetForegroundWindow(hwnd) };
                show_menu(hwnd, x, y);
            }
            WM_KEYDOWN if wparam.0 as u32 == 0x1B => {
                let _ = unsafe { DestroyWindow(hwnd) };
            }
            WM_CLOSE => {
                let _ = unsafe { DestroyWindow(hwnd) };
            }
            WM_DESTROY => {
                // The single release of the demo's state. The hidden host never
                // stored a pointer, so it has nothing to free here.
                if demo_state(hwnd).is_some() {
                    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
                    // SAFETY: the pointer was created by `Box::into_raw` for this
                    // window and is released exactly once.
                    unsafe {
                        let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        let mut state = Box::from_raw(raw as *mut DemoState);
                        state.release();
                    }
                    // Only the visible demo ends the process; destroying a hidden
                    // host must not quit its owner's message loop.
                    unsafe { PostQuitMessage(0) };
                }
            }
            _ => {}
        }
        // SAFETY: forwarding an unhandled message to the default procedure.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }
}

#[cfg(not(windows))]
mod imp {
    //! Off Windows there is no window procedure and no owner window.

    pub(super) fn create_host() -> Option<super::MenuHost> {
        None
    }

    pub(super) fn destroy_window(_hwnd: isize) {}

    pub(super) fn cursor_position() -> (i32, i32) {
        (0, 0)
    }

    pub(super) fn run_demo() -> std::io::Result<()> {
        Err(std::io::Error::other(
            "native menus need Windows: there is no HMENU to show here",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_title_names_the_demo() {
        assert_eq!(DEMO_TITLE, "Avro native menu demo");
    }

    #[cfg(windows)]
    #[test]
    fn a_hidden_menu_host_can_be_created_and_dropped() {
        // A session without a window station answers `None`; that is not a
        // failure of this code, so the check is conditional.
        let Some(host) = MenuHost::create() else {
            return;
        };
        assert_ne!(host.hwnd(), 0);
        drop(host);
    }
}
