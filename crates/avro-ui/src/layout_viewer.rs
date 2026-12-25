//! The built-in keyboard Layout Viewer.
//!
//! The viewer is part of the single `Avro Keyboard.exe`: the Top Bar opens it
//! in-process on a short-lived dedicated UI thread, so there is never a second
//! PID, and closing its window releases every GDI object and font it created.
//! The process's working set is trimmed when that thread exits. It reads the
//! same shipped layout documents the engines use, so the key caps show what
//! typing will actually emit.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use avro_core::layout::keymap::{KeyState, vk};
use avro_core::layout::{Layout, StudioEngine};

use crate::layouts::{self, LayoutEntry};

/// Keys drawn per physical keyboard row, in US keyboard order.
const PHYSICAL_ROWS: [&[(&str, u32)]; 4] = [
    &[
        ("`", vk::OEM_3),
        ("1", vk::DIGIT_1),
        ("2", vk::DIGIT_2),
        ("3", vk::DIGIT_3),
        ("4", vk::DIGIT_4),
        ("5", vk::DIGIT_5),
        ("6", vk::DIGIT_6),
        ("7", vk::DIGIT_7),
        ("8", vk::DIGIT_8),
        ("9", vk::DIGIT_9),
        ("0", vk::DIGIT_0),
        ("-", vk::OEM_MINUS),
        ("=", vk::OEM_PLUS),
    ],
    &[
        ("Q", vk::LETTER_A + 16),
        ("W", vk::LETTER_A + 22),
        ("E", vk::LETTER_A + 4),
        ("R", vk::LETTER_A + 17),
        ("T", vk::LETTER_A + 19),
        ("Y", vk::LETTER_A + 24),
        ("U", vk::LETTER_A + 20),
        ("I", vk::LETTER_A + 8),
        ("O", vk::LETTER_A + 14),
        ("P", vk::LETTER_A + 15),
        ("[", vk::OEM_4),
        ("]", vk::OEM_6),
        ("\\", vk::OEM_5),
    ],
    &[
        ("A", vk::LETTER_A),
        ("S", vk::LETTER_A + 18),
        ("D", vk::LETTER_A + 3),
        ("F", vk::LETTER_A + 5),
        ("G", vk::LETTER_A + 6),
        ("H", vk::LETTER_A + 7),
        ("J", vk::LETTER_A + 9),
        ("K", vk::LETTER_A + 10),
        ("L", vk::LETTER_A + 11),
        (";", vk::OEM_1),
        ("'", vk::OEM_7),
    ],
    &[
        ("Z", vk::LETTER_A + 25),
        ("X", vk::LETTER_A + 23),
        ("C", vk::LETTER_A + 2),
        ("V", vk::LETTER_A + 21),
        ("B", vk::LETTER_A + 1),
        ("N", vk::LETTER_A + 13),
        ("M", vk::LETTER_A + 12),
        (",", vk::OEM_COMMA),
        (".", vk::OEM_PERIOD),
        ("/", vk::OEM_2),
    ],
];

/// The maximum number of phonetic rules the preview lists.
const RULE_LIMIT: usize = 54;

/// Whether the in-process Layout Viewer window is currently open.
///
/// Only one viewer instance exists per process; asking again focuses the
/// existing window instead of creating another.
static VIEWER_OPEN: AtomicBool = AtomicBool::new(false);

/// One key cap in the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPreview {
    /// The US keyboard legend of the physical key.
    pub key: String,
    /// The unmodified output.
    pub normal: String,
    /// The Shift output.
    pub shift: String,
    /// The AltGr (link) output.
    pub alt_gr: String,
    /// The Shift+AltGr (link-shift) output.
    pub shift_alt_gr: String,
}

/// One phonetic rule listed by the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulePreview {
    /// The roman or regex pattern.
    pub pattern: String,
    /// The Bengali replacement.
    pub replacement: String,
}

/// Everything the Layout Viewer draws for one layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutPreview {
    /// The window title and layout name.
    pub title: String,
    /// The layout id and engine description.
    pub subtitle: String,
    /// A short developer/comment line.
    pub info: String,
    /// Fixed layouts: key caps grouped by physical row.
    pub rows: Vec<Vec<KeyPreview>>,
    /// Phonetic layouts: the first enabled rules.
    pub rules: Vec<RulePreview>,
}

impl LayoutPreview {
    /// A one-line summary for non-GUI runs and tests.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut lines = vec![self.title.clone(), self.subtitle.clone()];
        if !self.info.is_empty() {
            lines.push(self.info.clone());
        }
        for row in &self.rows {
            let mut entries = Vec::new();
            for key in row {
                if key.normal.is_empty()
                    && key.shift.is_empty()
                    && key.alt_gr.is_empty()
                    && key.shift_alt_gr.is_empty()
                {
                    continue;
                }
                let mut cell = format!("{}: {}", key.key, key.normal);
                if !key.shift.is_empty() {
                    cell.push_str(&format!(" / {}", key.shift));
                }
                if !key.alt_gr.is_empty() {
                    cell.push_str(&format!(" / AltGr {}", key.alt_gr));
                }
                if !key.shift_alt_gr.is_empty() {
                    cell.push_str(&format!(" / Shift+AltGr {}", key.shift_alt_gr));
                }
                entries.push(cell);
            }
            if !entries.is_empty() {
                lines.push(entries.join(" | "));
            }
        }
        for rule in &self.rules {
            lines.push(format!("{} → {}", rule.pattern, rule.replacement));
        }
        lines.join("\n")
    }
}

/// Builds the preview for `choice` (slug, name or JSON path), or the saved
/// active layout when `None`.
#[must_use]
pub fn preview_for(choice: Option<&str>) -> LayoutPreview {
    if let Some(arg) = choice.map(str::trim).filter(|value| !value.is_empty()) {
        if Path::new(arg).is_file() {
            return match std::fs::read(arg) {
                Ok(bytes) => match avro_core::layout::load_json(&bytes) {
                    Ok(layout) => preview_from_layout(&layout, layout.name.clone()),
                    Err(error) => error_preview(arg, &error.to_string()),
                },
                Err(error) => error_preview(arg, &error.to_string()),
            };
        }
        if let Some(entry) = entry_for_label(arg) {
            return preview_for_entry(&entry);
        }
        if let Some(document) = avro_config::shipped_layout_document(arg) {
            return match avro_core::layout::load_json(document.as_bytes()) {
                Ok(layout) => preview_from_layout(&layout, arg.to_owned()),
                Err(error) => error_preview(arg, &error.to_string()),
            };
        }
        return error_preview(arg, "The layout name is not known.");
    }

    let saved = crate::topbar::settings_file().map(|path| crate::settings_file::load_layout(&path));
    if let Some(saved) = saved
        && let Some(entry) = layouts::find_by_id_name(&saved.id, &saved.name)
    {
        return preview_for_entry(&entry);
    }
    preview_for_entry(&layouts::builtin_phonetic())
}

fn entry_for_label(value: &str) -> Option<LayoutEntry> {
    layouts::find_by_id_name(value, value)
}

fn error_preview(choice: &str, why: &str) -> LayoutPreview {
    LayoutPreview {
        title: format!("Layout Viewer — {choice}"),
        subtitle: String::from("Unknown or unreadable layout"),
        info: one_line(why, 200),
        rows: Vec::new(),
        rules: Vec::new(),
    }
}

fn preview_for_entry(entry: &LayoutEntry) -> LayoutPreview {
    if entry.slug == avro_core::dispatch::PHONETIC_LAYOUT_ID {
        return LayoutPreview {
            title: entry.label.clone(),
            subtitle: String::from("Avro Phonetic · Unicode / ANSI output"),
            info: String::from(
                "Type romanised English in any TSF or Hook-backed application. Candidates appear above the caret; choose other phonetic rulesets from the Top Bar layout menu.",
            ),
            rows: Vec::new(),
            rules: Vec::new(),
        };
    }
    let Some(document) = layouts::document_for_entry(entry) else {
        return error_preview(
            &entry.slug,
            "The layout document is not included in this build.",
        );
    };
    match avro_core::layout::load_json(document.as_bytes()) {
        Ok(layout) => preview_from_layout(&layout, entry.label.clone()),
        Err(error) => error_preview(&entry.slug, &error.to_string()),
    }
}

fn preview_from_layout(layout: &Layout, title: String) -> LayoutPreview {
    if let Some(studio) = &layout.studio {
        if studio.engine == StudioEngine::Phonetic {
            let total = studio
                .phonetic
                .rules
                .iter()
                .filter(|rule| rule.enabled)
                .count();
            let rules = studio
                .phonetic
                .rules
                .iter()
                .filter(|rule| rule.enabled)
                .take(RULE_LIMIT)
                .map(|rule| RulePreview {
                    pattern: rule.pattern.clone(),
                    replacement: rule.replacement.clone(),
                })
                .collect();
            let mut info = Vec::new();
            if !studio.meta_developer.is_empty() {
                info.push(studio.meta_developer.clone());
            }
            if !studio.meta_comment.is_empty() {
                info.push(studio.meta_comment.replace(['\r', '\n'], " "));
            }
            if let Some(compat) = &studio.phonetic.compat {
                info.push(format!("compat: {compat}"));
            }
            return LayoutPreview {
                title,
                subtitle: format!(
                    "Phonetic layout · id {} · {total} enabled rules{}",
                    layout.id,
                    if total > RULE_LIMIT {
                        format!(" (showing first {RULE_LIMIT})")
                    } else {
                        String::new()
                    }
                ),
                info: one_line(&info.join(" · "), 180),
                rows: Vec::new(),
                rules,
            };
        }
    }

    let mut info = Vec::new();
    if let Some(studio) = &layout.studio {
        if !studio.meta_developer.is_empty() {
            info.push(studio.meta_developer.clone());
        }
        if !studio.meta_comment.is_empty() {
            info.push(studio.meta_comment.replace(['\r', '\n'], " "));
        }
    }
    let engine = layout
        .studio
        .as_ref()
        .map_or("legacy", |studio| match studio.engine {
            StudioEngine::Fixed => "fixed",
            StudioEngine::Phonetic => "phonetic",
        });
    LayoutPreview {
        title,
        subtitle: format!(
            "Layout id {} · {engine} · Normal / Shift / AltGr / Shift+AltGr",
            layout.id
        ),
        info: one_line(&info.join(" · "), 180),
        rows: build_rows(layout),
        rules: Vec::new(),
    }
}

fn build_rows(layout: &Layout) -> Vec<Vec<KeyPreview>> {
    let normal = KeyState::plain();
    let shift = KeyState {
        shift: true,
        ..KeyState::plain()
    };
    let alt_gr = KeyState {
        alt_gr: true,
        ..KeyState::plain()
    };
    let shift_alt_gr = KeyState {
        shift: true,
        alt_gr: true,
        ..KeyState::plain()
    };
    PHYSICAL_ROWS
        .iter()
        .map(|row| {
            row.iter()
                .map(|&(legend, code)| KeyPreview {
                    key: legend.to_owned(),
                    normal: layout
                        .character_for(code, normal)
                        .unwrap_or_default()
                        .to_owned(),
                    shift: layout
                        .character_for(code, shift)
                        .unwrap_or_default()
                        .to_owned(),
                    alt_gr: layout
                        .character_for(code, alt_gr)
                        .unwrap_or_default()
                        .to_owned(),
                    shift_alt_gr: layout
                        .character_for(code, shift_alt_gr)
                        .unwrap_or_default()
                        .to_owned(),
                })
                .collect()
        })
        .collect()
}

fn one_line(text: &str, limit: usize) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= limit {
        collapsed
    } else {
        let mut short: String = collapsed.chars().take(limit.saturating_sub(1)).collect();
        short.push('…');
        short
    }
}

/// Opens the viewer window on Windows and blocks until it closes.
///
/// # Errors
///
/// When the platform window cannot be created.
pub fn run(choice: Option<&str>) -> Result<(), String> {
    let preview = preview_for(choice);
    imp::show(&preview)
}

/// Opens the viewer for the active layout, in this process.
///
/// Returns false only when the viewer thread could not be started. A second
/// request while the window is already open focuses that window and returns
/// true without creating another process or window.
pub fn open_active() -> bool {
    open_in_process(active_layout_slug().as_deref())
}

/// Opens the Layout Viewer for `choice` (layout slug or display name) in this
/// process on a short-lived thread.
///
/// The UI event loop stays responsive; the viewer owns its own messages and
/// every GDI object is destroyed before the thread exits. No child process is
/// started. The working set is trimmed after the window has been released.
pub fn open_in_process(choice: Option<&str>) -> bool {
    let preview = preview_for(choice);
    if VIEWER_OPEN.load(Ordering::Acquire) {
        let title = format!("Avro Layout Viewer — {}", preview.title);
        if let Some(hwnd) = crate::window_presentation::find_window_by_title(&title) {
            let _ = crate::window_presentation::present_avro_window(
                hwnd,
                crate::window_presentation::dialog_options(),
            );
        }
        return true;
    }
    if VIEWER_OPEN
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return open_in_process(Some(&preview.title));
    }
    struct ViewerOpenGuard;
    impl Drop for ViewerOpenGuard {
        fn drop(&mut self) {
            VIEWER_OPEN.store(false, Ordering::Release);
        }
    }
    let spawned = std::thread::Builder::new()
        .name(String::from("avro-layout-viewer"))
        .spawn(move || {
            let _guard = ViewerOpenGuard;
            let _ = imp::show(&preview);
            // Fonts, brushes and the backing surface were owned by this
            // thread's `State`; after `show` returns they are gone.
            crate::memory::trim_process_memory();
        });
    match spawned {
        Ok(_) => true,
        Err(_) => {
            VIEWER_OPEN.store(false, Ordering::Release);
            false
        }
    }
}

fn active_layout_slug() -> Option<String> {
    let path = crate::topbar::settings_file()?;
    let saved = crate::settings_file::load_layout(&path);
    layouts::find_by_id_name(&saved.id, &saved.name).map(|entry| entry.slug)
}

#[cfg(not(windows))]
mod imp {
    use super::LayoutPreview;

    pub(super) fn show(preview: &LayoutPreview) -> Result<(), String> {
        println!("{}", preview.summary());
        Ok(())
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::thread_local;

    use super::LayoutPreview;

    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_PAINT: u32 = 0x000F;
    const WM_CLOSE: u32 = 0x0010;
    const WM_DESTROY: u32 = 0x0002;
    const WM_SIZE: u32 = 0x0005;
    const WM_KEYDOWN: u32 = 0x0100;
    const VK_ESCAPE: usize = 0x1B;
    const WS_OVERLAPPED_WINDOW: u32 = 0x00C0_0000 | 0x0008_0000 | 0x0002_0000;
    const IDC_ARROW: usize = 32512;

    const DT_CENTER: u32 = 0x0000_0001;
    const DT_RIGHT: u32 = 0x0000_0002;
    const DT_VCENTER: u32 = 0x0000_0004;
    const DT_BOTTOM: u32 = 0x0000_0008;
    const DT_WORDBREAK: u32 = 0x0000_0010;
    const DT_SINGLELINE: u32 = 0x0000_0020;
    const DT_NOPREFIX: u32 = 0x0000_0800;
    const DT_END_ELLIPSIS: u32 = 0x0000_8000;

    const COLOR_WHITE: u32 = 0x00FF_FFFF;
    const COLOR_PAGE: u32 = 0x00F8_F5F2;
    const COLOR_TEXT: u32 = 0x0037_291F;
    const COLOR_MUTED: u32 = 0x007E_6C60;
    const COLOR_ACCENT: u32 = 0x00D8_5A1D;
    const COLOR_KEY: u32 = 0x00FF_FFFF;
    const COLOR_BORDER: u32 = 0x00D0_C4B8;

    const KEY_WIDTH: i32 = 66;
    const KEY_HEIGHT: i32 = 66;
    const KEY_GAP: i32 = 6;
    const RULE_COLUMNS: usize = 3;

    thread_local! {
        static STATE: std::cell::RefCell<Option<State>> = const { std::cell::RefCell::new(None) };
    }

    struct State {
        preview: LayoutPreview,
        title_font: isize,
        body_font: isize,
        small_font: isize,
        tiny_font: isize,
    }

    impl State {
        fn new(preview: LayoutPreview) -> Self {
            Self {
                preview,
                title_font: make_font(25, 600, "Segoe UI"),
                body_font: make_font(20, 400, "Nirmala UI"),
                small_font: make_font(13, 400, "Segoe UI"),
                tiny_font: make_font(12, 400, "Segoe UI"),
            }
        }
    }

    impl Drop for State {
        fn drop(&mut self) {
            for font in [
                self.title_font,
                self.body_font,
                self.small_font,
                self.tiny_font,
            ] {
                if font != 0 {
                    // SAFETY: the handle came from CreateFontW and is not selected
                    // into a device context when the window is gone.
                    unsafe { DeleteObject(font) };
                }
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    impl Rect {
        const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
            Self {
                left,
                top,
                right,
                bottom,
            }
        }
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Message {
        window: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        point: Point,
    }

    #[repr(C)]
    struct WndClassW {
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

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct PaintStruct {
        hdc: isize,
        f_erase: i32,
        rc_paint: Rect,
        restore: i32,
        inc_update: i32,
        reserved: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassW(class: *const WndClassW) -> u16;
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
        fn UpdateWindow(window: isize) -> i32;
        #[allow(clashing_extern_declarations)]
        fn GetMessageW(message: *mut Message, window: isize, min: u32, max: u32) -> i32;
        fn TranslateMessage(message: *const Message) -> i32;
        fn DispatchMessageW(message: *const Message) -> isize;
        fn PostQuitMessage(code: i32);
        fn PostMessageW(window: isize, message: u32, wparam: usize, lparam: isize) -> i32;
        fn InvalidateRect(window: isize, rect: *const Rect, erase: i32) -> i32;
        fn GetClientRect(window: isize, rect: *mut Rect) -> i32;
        fn BeginPaint(window: isize, paint: *mut core::ffi::c_void) -> isize;
        fn EndPaint(window: isize, paint: *const core::ffi::c_void) -> i32;
        fn FillRect(hdc: isize, rect: *const Rect, brush: isize) -> i32;
        fn FrameRect(hdc: isize, rect: *const Rect, brush: isize) -> i32;
        fn DrawTextW(
            hdc: isize,
            text: *const u16,
            length: i32,
            rect: *mut Rect,
            format: u32,
        ) -> i32;
        fn SelectObject(hdc: isize, object: isize) -> isize;
        fn DeleteObject(object: isize) -> i32;
        fn SetBkMode(hdc: isize, mode: i32) -> i32;
        fn SetTextColor(hdc: isize, color: u32) -> u32;
        fn LoadCursorW(instance: isize, name: *const u16) -> isize;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateFontW(
            height: i32,
            width: i32,
            escapement: i32,
            orientation: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strike_out: u32,
            char_set: u32,
            out_precision: u32,
            clip_precision: u32,
            quality: u32,
            pitch_and_family: u32,
            face: *const u16,
        ) -> isize;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateSolidBrush(color: u32) -> isize;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn make_font(height: i32, weight: i32, face: &str) -> isize {
        let face = wide(face);
        // SAFETY: `face` is a NUL-terminated UTF-16 string live for the call.
        unsafe {
            CreateFontW(
                -height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                0,
                0,
                face.as_ptr(),
            )
        }
    }

    fn draw_text(hdc: isize, text: &str, mut rect: Rect, font: isize, color: u32, format: u32) {
        if text.is_empty() {
            return;
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        let length = i32::try_from(units.len()).unwrap_or(i32::MAX);
        let previous = if font != 0 {
            // SAFETY: both handles are live device-context/GDI handles.
            unsafe { SelectObject(hdc, font) }
        } else {
            0
        };
        // SAFETY: `units` lives for the call, `rect` is a live out-value, and
        // all other arguments are plain integers.
        unsafe {
            SetBkMode(hdc, 1);
            SetTextColor(hdc, color);
            DrawTextW(
                hdc,
                units.as_ptr(),
                length,
                &raw mut rect,
                format | DT_NOPREFIX,
            );
        }
        if previous != 0 && previous != font {
            // SAFETY: restore the font that was selected before this call.
            unsafe { SelectObject(hdc, previous) };
        }
    }

    fn paint(window: isize) {
        let mut paint = PaintStruct::default();
        // SAFETY: `paint` is a live out-structure for the call.
        let hdc = unsafe { BeginPaint(window, (&raw mut paint).cast::<core::ffi::c_void>()) };
        if hdc == 0 {
            return;
        }
        let mut client = Rect::default();
        // SAFETY: `client` is a live out-structure and `window` is a live HWND.
        unsafe { GetClientRect(window, &raw mut client) };
        STATE.with(|slot| {
            if let Some(state) = slot.borrow().as_ref() {
                draw_screen(hdc, client, state);
            }
        });
        // SAFETY: `paint` was filled by BeginPaint for this window.
        unsafe { EndPaint(window, (&raw const paint).cast::<core::ffi::c_void>()) };
    }

    fn draw_screen(hdc: isize, client: Rect, state: &State) {
        let white = unsafe { CreateSolidBrush(COLOR_WHITE) };
        let page = unsafe { CreateSolidBrush(COLOR_PAGE) };
        let key = unsafe { CreateSolidBrush(COLOR_KEY) };
        let border = unsafe { CreateSolidBrush(COLOR_BORDER) };

        unsafe {
            FillRect(hdc, &raw const client, white);
        }
        let width = client.right - client.left;
        let height = client.bottom - client.top;
        draw_text(
            hdc,
            &state.preview.title,
            Rect::new(24, 14, width - 24, 48),
            state.title_font,
            COLOR_TEXT,
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        draw_text(
            hdc,
            &state.preview.subtitle,
            Rect::new(24, 50, width - 24, 70),
            state.small_font,
            COLOR_MUTED,
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        if !state.preview.info.is_empty() {
            draw_text(
                hdc,
                &state.preview.info,
                Rect::new(24, 72, width - 24, 102),
                state.tiny_font,
                COLOR_MUTED,
                DT_WORDBREAK | DT_END_ELLIPSIS,
            );
        }

        if !state.preview.rows.is_empty() {
            let mut y = 112;
            for row in &state.preview.rows {
                let count = i32::try_from(row.len()).unwrap_or(0);
                let total = count * KEY_WIDTH + (count - 1).max(0) * KEY_GAP;
                let start_x = (width - total) / 2;
                for (index, cap) in row.iter().enumerate() {
                    let x = start_x + i32::try_from(index).unwrap_or(0) * (KEY_WIDTH + KEY_GAP);
                    let rect = Rect::new(x, y, x + KEY_WIDTH, y + KEY_HEIGHT);
                    unsafe {
                        FillRect(hdc, &raw const rect, key);
                        FrameRect(hdc, &raw const rect, border);
                    }
                    draw_text(
                        hdc,
                        &cap.key,
                        Rect::new(x + 5, y + 2, x + 32, y + 17),
                        state.tiny_font,
                        COLOR_MUTED,
                        DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    draw_text(
                        hdc,
                        &cap.shift,
                        Rect::new(x + 24, y + 2, x + 62, y + 17),
                        state.tiny_font,
                        COLOR_MUTED,
                        DT_RIGHT | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    draw_text(
                        hdc,
                        &cap.normal,
                        Rect::new(x + 4, y + 16, x + 62, y + 48),
                        state.body_font,
                        COLOR_TEXT,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    draw_text(
                        hdc,
                        &cap.shift_alt_gr,
                        Rect::new(x + 4, y + 46, x + 48, y + 62),
                        state.tiny_font,
                        COLOR_MUTED,
                        DT_SINGLELINE | DT_BOTTOM | DT_END_ELLIPSIS,
                    );
                    draw_text(
                        hdc,
                        &cap.alt_gr,
                        Rect::new(x + 18, y + 46, x + 62, y + 62),
                        state.tiny_font,
                        COLOR_ACCENT,
                        DT_RIGHT | DT_SINGLELINE | DT_BOTTOM | DT_END_ELLIPSIS,
                    );
                }
                y += KEY_HEIGHT + KEY_GAP;
            }
            draw_text(
                hdc,
                "Normal · Shift (top right) · AltGr (bottom right, blue) · Shift+AltGr (bottom left)",
                Rect::new(24, height - 28, width - 24, height - 8),
                state.tiny_font,
                COLOR_MUTED,
                DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        } else if !state.preview.rules.is_empty() {
            let margin = 24;
            let gap = 12;
            let available = width - margin * 2 - gap * (RULE_COLUMNS as i32 - 1);
            let cell_width = available / RULE_COLUMNS as i32;
            let row_height = 24;
            for (index, rule) in state.preview.rules.iter().enumerate() {
                let column = index % RULE_COLUMNS;
                let row = index / RULE_COLUMNS;
                let left = margin + column as i32 * (cell_width + gap);
                let top = 112 + row as i32 * row_height;
                let rect = Rect::new(left, top, left + cell_width, top + row_height);
                unsafe {
                    FillRect(hdc, &raw const rect, page);
                }
                let line = format!("{}  →  {}", rule.pattern, rule.replacement);
                draw_text(
                    hdc,
                    &line,
                    Rect::new(left + 6, top, left + cell_width - 6, top + row_height),
                    state.body_font,
                    COLOR_TEXT,
                    DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
        } else {
            draw_text(
                hdc,
                "No per-key or phonetic rule table is available for this layout.",
                Rect::new(24, 120, width - 24, 150),
                state.small_font,
                COLOR_MUTED,
                DT_CENTER | DT_SINGLELINE,
            );
        }

        for brush in [white, page, key, border] {
            if brush != 0 {
                unsafe { DeleteObject(brush) };
            }
        }
    }

    unsafe extern "system" fn window_proc(
        window: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        match message {
            WM_PAINT => {
                paint(window);
                0
            }
            WM_ERASEBKGND => 1,
            WM_SIZE => {
                // SAFETY: `window` is live; null rect invalidates the client area.
                unsafe { InvalidateRect(window, std::ptr::null(), 1) };
                0
            }
            WM_KEYDOWN if wparam == VK_ESCAPE => {
                // SAFETY: posting a plain message to a live window.
                unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
                0
            }
            WM_CLOSE => {
                // SAFETY: `window` is the live window receiving this message.
                unsafe { DestroyWindow(window) };
                0
            }
            WM_DESTROY => {
                // SAFETY: PostQuitMessage has no preconditions.
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => {
                // SAFETY: forwarding an unhandled message to the default proc.
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
    }

    pub(super) fn show(preview: &LayoutPreview) -> Result<(), String> {
        STATE.with(|slot| *slot.borrow_mut() = Some(State::new(preview.clone())));

        let class_name = wide("AvroLayoutViewer");
        let title = wide(&format!("Avro Layout Viewer — {}", preview.title));
        // SAFETY: asking for this executable's module handle.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        // SAFETY: the stock arrow cursor resource is always available.
        let cursor = unsafe { LoadCursorW(0, IDC_ARROW as *const u16) };
        let class = WndClassW {
            style: 0,
            wnd_proc: Some(window_proc),
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon: 0,
            cursor,
            background: 0,
            menu_name: std::ptr::null(),
            class_name: class_name.as_ptr(),
        };
        // SAFETY: `class` and its class name are live for the call.
        unsafe { RegisterClassW(&raw const class) };
        let height = if preview.rules.is_empty() { 540 } else { 640 };
        // SAFETY: class name, title, and instance are live for the call.
        let window = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED_WINDOW,
                80,
                80,
                1040,
                height,
                0,
                0,
                instance,
                std::ptr::null_mut(),
            )
        };
        if window == 0 {
            STATE.with(|slot| {
                slot.borrow_mut().take();
            });
            return Err(String::from("Layout Viewer window could not be created."));
        }
        // SAFETY: `window` is a live window handle.
        unsafe {
            crate::window_presentation::present_avro_window(
                window,
                crate::window_presentation::dialog_options(),
            );
            UpdateWindow(window);
        }
        let mut message = Message {
            window: 0,
            message: 0,
            wparam: 0,
            lparam: 0,
            time: 0,
            point: Point { x: 0, y: 0 },
        };
        loop {
            // SAFETY: `message` is a live out-structure for this thread.
            let got = unsafe { GetMessageW(&raw mut message, 0, 0, 0) };
            if got <= 0 {
                break;
            }
            // SAFETY: `message` was filled by GetMessageW; translating and
            // dispatching it is the standard loop.
            unsafe {
                TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
        STATE.with(|slot| {
            slot.borrow_mut().take();
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_studio_layout_exposes_its_key_layers() {
        let preview = preview_for(Some("bijoy-layout"));
        assert_eq!(preview.title, "Bijoy Layout");
        assert_eq!(preview.rows.len(), 4);
        let row_q = preview
            .rows
            .iter()
            .flatten()
            .find(|key| key.key == "Q")
            .expect("the Q key");
        assert_eq!(row_q.normal, "ঙ");
        assert_eq!(row_q.shift, "ং");
        let row_a = preview
            .rows
            .iter()
            .flatten()
            .find(|key| key.key == "A")
            .expect("the A key");
        assert_eq!(row_a.normal, "ৃ");
        assert_eq!(row_a.alt_gr, "ঋ");
    }

    #[test]
    fn a_phonetic_studio_layout_lists_rules_not_keycaps() {
        let preview = preview_for(Some("avro-phonetic-official"));
        assert!(preview.rows.is_empty());
        assert!(!preview.rules.is_empty());
        assert!(preview.rules.len() <= RULE_LIMIT);
        assert!(
            preview
                .rules
                .iter()
                .all(|rule| !rule.pattern.is_empty() && !rule.replacement.is_empty())
        );
    }

    #[test]
    fn the_default_phonetic_layout_has_a_description() {
        let preview = preview_for(Some("Avro Phonetic (English to Bangla)"));
        assert!(preview.rows.is_empty());
        assert!(preview.rules.is_empty());
        assert!(preview.info.contains("romanised"));
        assert!(preview.summary().contains("Avro Phonetic"));
    }

    #[test]
    fn an_unknown_layout_is_reported_not_drawn_as_another() {
        let preview = preview_for(Some("no-such-layout"));
        assert!(preview.rows.is_empty());
        assert!(preview.rules.is_empty());
        assert!(preview.info.contains("not known"));
    }
}
