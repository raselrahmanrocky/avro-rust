//! Native Windows menu visuals for the Top Bar's own menu panels.
//!
//! The bar draws its menus inside its own window, so the menu is not a Win32
//! `HMENU`. Its check/radio tile, submenu arrow and hover colour still come from
//! the Windows theme engine through `uxtheme.dll`: each part is rendered with
//! `DrawThemeBackground` into a small in-memory bitmap at startup, then handed
//! to Slint as an image or a colour. There are no image files for these parts.
//!
//! Off Windows the assets are empty and the hover colour is the old light blue;
//! the bar itself is a Windows target.

use slint::{Color, Image};

/// The menu visuals the bar's `MenuTheme` global reads.
pub(crate) struct ThemeAssets {
    /// A checked check-box tile (22 x 22).
    pub check_tile: Image,
    /// A checked check-box tile on a hot row (22 x 22).
    pub check_tile_hot: Image,
    /// A selected radio tile (22 x 22).
    pub radio_tile: Image,
    /// A selected radio tile on a hot row (22 x 22).
    pub radio_tile_hot: Image,
    /// The submenu arrow on the normal row background (13 x 22).
    pub arrow: Image,
    /// The submenu arrow on the hot row background (13 x 22).
    pub arrow_hot: Image,
    /// The hot-item fill colour.
    pub hover: Color,
    /// The hot row's check-column fill colour.
    pub gutter_hover: Color,
}

impl ThemeAssets {
    /// Asks Windows for the current menu theme and renders its parts.
    pub(crate) fn load() -> Self {
        imp::load()
    }
}

#[cfg(not(windows))]
mod imp {
    use super::ThemeAssets;
    use slint::Color;

    pub(super) fn load() -> ThemeAssets {
        ThemeAssets {
            check_tile: slint::Image::default(),
            check_tile_hot: slint::Image::default(),
            radio_tile: slint::Image::default(),
            radio_tile_hot: slint::Image::default(),
            arrow: slint::Image::default(),
            arrow_hot: slint::Image::default(),
            hover: Color::from_rgb_u8(0x91, 0xc9, 0xf7),
            gutter_hover: Color::from_rgb_u8(0x90, 0xc8, 0xf6),
        }
    }
}

#[cfg(windows)]
mod imp {
    //! The Win32 half: render the `MENU` theme parts into RGBA images.

    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null;

    use slint::{Color, Image, Rgba8Pixel, SharedPixelBuffer};

    use super::ThemeAssets;

    /// The Menu control class passed to `OpenThemeData`.
    const MENU_CLASS: [u16; 5] = [b'M' as u16, b'E' as u16, b'N' as u16, b'U' as u16, 0];

    /// The `uxtheme.dll` file name.
    const UXTHEME_DLL: [u16; 12] = [
        b'u' as u16,
        b'x' as u16,
        b't' as u16,
        b'h' as u16,
        b'e' as u16,
        b'm' as u16,
        b'e' as u16,
        b'.' as u16,
        b'd' as u16,
        b'l' as u16,
        b'l' as u16,
        0,
    ];

    /// The `MENU` theme parts and states (`vssym32.h`).
    const MENU_POPUPCHECK: i32 = 11;
    const MENU_POPUPITEM: i32 = 14;
    const MENU_POPUPSUBMENU: i32 = 16;
    const MC_CHECKMARKNORMAL: i32 = 1;
    const MC_BULLETNORMAL: i32 = 3;
    const MPI_HOT: i32 = 2;
    const MSM_NORMAL: i32 = 1;

    /// Check-tile backgrounds from Avro's Windows10 menu style: the normal
    /// tile is #90c8f6 and the hot tile is #56b0fa.
    const TILE_BG_NORMAL: [u8; 3] = [0x90, 0xc8, 0xf6];
    const TILE_BG_HOT: [u8; 3] = [0x56, 0xb0, 0xfa];

    /// `GetSysColor` indices used when the theme is unavailable.
    const COLOR_HIGHLIGHT: i32 = 13;
    const COLOR_MENUHILIGHT: i32 = 29;

    /// `DrawFrameControl` fallback when visual styles are switched off.
    const DFC_MENU: u32 = 2;
    const DFCS_MENUARROW: u32 = 0;
    const DFCS_MENUCHECK: u32 = 1;
    const DFCS_MENUBULLET: u32 = 2;

    /// The item-area background the normal arrow image blends into.
    const ITEM_BG: [u8; 3] = [0xf2, 0xf2, 0xf2];

    /// A Win32 `RECT`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    /// A Win32 `BITMAPINFOHEADER`.
    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_pels_per_meter: i32,
        y_pels_per_meter: i32,
        clr_used: u32,
        clr_important: u32,
    }

    /// A Win32 `BITMAPINFO` with one spare colour entry.
    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 3],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDC(window: isize) -> isize;
        fn ReleaseDC(window: isize, dc: isize) -> i32;
        fn GetSysColor(index: i32) -> u32;
        fn DrawFrameControl(dc: isize, rect: *const Rect, kind: u32, state: u32) -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(dc: isize) -> isize;
        fn CreateDIBSection(
            dc: isize,
            info: *const BitmapInfo,
            usage: u32,
            bits: *mut *mut c_void,
            section: isize,
            offset: u32,
        ) -> isize;
        fn DeleteDC(dc: isize) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> isize;
        fn GetProcAddress(module: isize, name: *const u8) -> isize;
        fn FreeLibrary(module: isize) -> i32;
    }

    type OpenThemeDataFn = unsafe extern "system" fn(isize, *const u16) -> isize;
    type CloseThemeDataFn = unsafe extern "system" fn(isize) -> i32;
    type DrawThemeBackgroundFn =
        unsafe extern "system" fn(isize, isize, i32, i32, *const Rect, *const Rect) -> i32;

    /// The three `uxtheme.dll` entry points, loaded on demand so the build does
    /// not need a `libuxtheme` import library.
    struct UxTheme {
        module: isize,
        open: OpenThemeDataFn,
        close: CloseThemeDataFn,
        draw: DrawThemeBackgroundFn,
    }

    impl UxTheme {
        fn load() -> Option<Self> {
            // SAFETY: `UXTHEME_DLL` is a static NUL-terminated wide string.
            let module = unsafe { LoadLibraryW(UXTHEME_DLL.as_ptr()) };
            if module == 0 {
                return None;
            }
            let open = symbol::<OpenThemeDataFn>(module, b"OpenThemeData\0");
            let close = symbol::<CloseThemeDataFn>(module, b"CloseThemeData\0");
            let draw = symbol::<DrawThemeBackgroundFn>(module, b"DrawThemeBackground\0");
            match (open, close, draw) {
                (Some(open), Some(close), Some(draw)) => Some(Self {
                    module,
                    open,
                    close,
                    draw,
                }),
                _ => {
                    // SAFETY: `module` came from `LoadLibraryW`.
                    unsafe {
                        FreeLibrary(module);
                    }
                    None
                }
            }
        }
    }

    /// Looks up one function in a loaded module.
    fn symbol<T: Copy>(module: isize, name: &[u8]) -> Option<T> {
        // SAFETY: the module handle is live and `name` is NUL-terminated.
        let address = unsafe { GetProcAddress(module, name.as_ptr()) };
        if address == 0 {
            return None;
        }
        // SAFETY: the caller names a function with this exact Win32 signature.
        Some(unsafe { std::mem::transmute_copy::<isize, T>(&address) })
    }

    /// A top-down 32-bit DIB that the theme engine can draw into.
    struct Canvas {
        dc: isize,
        bitmap: isize,
        old_bitmap: isize,
        bits: *mut u8,
        width: usize,
        height: usize,
    }

    impl Canvas {
        fn new(screen: isize, width: usize, height: usize, background: [u8; 3]) -> Option<Self> {
            if screen == 0 {
                return None;
            }
            // SAFETY: `screen` is the live screen DC.
            let dc = unsafe { CreateCompatibleDC(screen) };
            if dc == 0 {
                return None;
            }
            let info = BitmapInfo {
                header: BitmapInfoHeader {
                    size: u32::try_from(size_of::<BitmapInfoHeader>()).ok()?,
                    width: i32::try_from(width).ok()?,
                    height: -i32::try_from(height).ok()?,
                    planes: 1,
                    bit_count: 32,
                    compression: 0,
                    size_image: 0,
                    x_pels_per_meter: 0,
                    y_pels_per_meter: 0,
                    clr_used: 0,
                    clr_important: 0,
                },
                colors: [0; 3],
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            // SAFETY: the DC is live and `info` and `bits` are valid pointers.
            let bitmap = unsafe { CreateDIBSection(dc, &raw const info, 0, &raw mut bits, 0, 0) };
            if bitmap == 0 || bits.is_null() {
                // SAFETY: `dc` came from `CreateCompatibleDC`.
                unsafe {
                    DeleteDC(dc);
                }
                return None;
            }
            let old_bitmap = select_object(dc, bitmap);
            let mut canvas = Self {
                dc,
                bitmap,
                old_bitmap,
                bits: bits.cast::<u8>(),
                width,
                height,
            };
            canvas.fill(background);
            Some(canvas)
        }

        fn fill(&mut self, rgb: [u8; 3]) {
            let len = self.width * self.height * 4;
            // SAFETY: `bits` is the DIB's live pixel memory, `len` bytes long.
            let bytes = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
            for pixel in bytes.chunks_exact_mut(4) {
                pixel[0] = rgb[2];
                pixel[1] = rgb[1];
                pixel[2] = rgb[0];
                pixel[3] = 255;
            }
        }

        fn draw_theme(
            &mut self,
            library: Option<&UxTheme>,
            theme: isize,
            part: i32,
            state: i32,
            rect: Rect,
        ) -> bool {
            let Some(library) = library else {
                return false;
            };
            if theme == 0 {
                return false;
            }
            // SAFETY: the theme handle came from `OpenThemeData`, the DC and
            // pixel memory are live, and the rectangle is a local value.
            let result = unsafe {
                (library.draw)(theme, self.dc, part, state, &raw const rect, null())
            };
            result >= 0
        }

        fn draw_control(&mut self, kind: u32, state: u32, rect: Rect) -> bool {
            // SAFETY: the DC is a live memory DC and the rectangle is local.
            unsafe { DrawFrameControl(self.dc, &raw const rect, kind, state) != 0 }
        }

        fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
            let offset = (y * self.width + x) * 4;
            // SAFETY: `offset + 4` is inside the DIB's pixel memory.
            let bytes = unsafe { std::slice::from_raw_parts(self.bits.add(offset), 4) };
            [bytes[2], bytes[1], bytes[0]]
        }

        fn finish(self) -> Image {
            let mut buffer =
                SharedPixelBuffer::<Rgba8Pixel>::new(self.width as u32, self.height as u32);
            let len = self.width * self.height * 4;
            // SAFETY: `bits` is the live DIB memory, `len` bytes long.
            let source = unsafe { std::slice::from_raw_parts(self.bits, len) };
            let target = buffer.make_mut_bytes();
            for (dst, src) in target.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = 255;
            }
            // SAFETY: restore the original bitmap before deleting the DIB.
            unsafe {
                select_object(self.dc, self.old_bitmap);
                delete_object(self.bitmap);
                DeleteDC(self.dc);
            }
            Image::from_rgba8(buffer)
        }
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn SelectObject(dc: isize, object: isize) -> isize;
        fn DeleteObject(object: isize) -> i32;
    }

    /// `SelectObject` wrapper matching the shared `isize` handle convention.
    fn select_object(dc: isize, object: isize) -> isize {
        // SAFETY: both handles are live GDI objects.
        unsafe { SelectObject(dc, object) }
    }

    /// `DeleteObject` wrapper matching the shared `isize` handle convention.
    fn delete_object(object: isize) -> i32 {
        // SAFETY: `object` is a GDI object created by this module.
        unsafe { DeleteObject(object) }
    }

    /// The system hover colour when the menu theme cannot be rendered.
    fn system_hover() -> [u8; 3] {
        // SAFETY: `GetSysColor` takes an index and has no other preconditions.
        let mut color = unsafe { GetSysColor(COLOR_MENUHILIGHT) };
        if color == 0 {
            // SAFETY: as above.
            color = unsafe { GetSysColor(COLOR_HIGHLIGHT) };
        }
        [
            (color & 0xff) as u8,
            ((color >> 8) & 0xff) as u8,
            ((color >> 16) & 0xff) as u8,
        ]
    }

    /// Renders the hot menu item and returns its fill colour.
    fn hover_color(
        screen: isize,
        library: Option<&UxTheme>,
        theme: isize,
    ) -> [u8; 3] {
        let Some(mut canvas) = Canvas::new(screen, 4, 22, ITEM_BG) else {
            return system_hover();
        };
        let rect = Rect {
            left: 0,
            top: 0,
            right: 4,
            bottom: 22,
        };
        if canvas.draw_theme(library, theme, MENU_POPUPITEM, MPI_HOT, rect) {
            canvas.pixel(1, 11)
        } else {
            system_hover()
        }
    }

    /// Renders a 22 x 22 check-box or radio tile: the style's background
    /// colour, with the theme engine's check mark or bullet drawn over it.
    fn tile(
        screen: isize,
        library: Option<&UxTheme>,
        theme: isize,
        background: [u8; 3],
        check_state: i32,
        fallback_state: u32,
    ) -> Image {
        let Some(mut canvas) = Canvas::new(screen, 22, 22, background) else {
            return Image::default();
        };
        let full = Rect {
            left: 0,
            top: 0,
            right: 22,
            bottom: 22,
        };
        if !canvas.draw_theme(library, theme, MENU_POPUPCHECK, check_state, full) {
            // Visual styles are off: ask the classic menu frame control.
            canvas.draw_control(
                DFC_MENU,
                fallback_state,
                Rect {
                    left: 3,
                    top: 3,
                    right: 19,
                    bottom: 19,
                },
            );
        }
        canvas.finish()
    }

    /// Renders the 13 x 22 submenu-arrow tile for a normal or hot row.
    fn arrow(
        screen: isize,
        library: Option<&UxTheme>,
        theme: isize,
        hot: bool,
        hover: [u8; 3],
    ) -> Image {
        let Some(mut canvas) = Canvas::new(screen, 13, 22, ITEM_BG) else {
            return Image::default();
        };
        if hot {
            let full = Rect {
                left: 0,
                top: 0,
                right: 13,
                bottom: 22,
            };
            if !canvas.draw_theme(library, theme, MENU_POPUPITEM, MPI_HOT, full) {
                canvas.fill(hover);
            }
        }
        let arrow_rect = Rect {
            left: 0,
            top: 6,
            right: 9,
            bottom: 15,
        };
        if !canvas.draw_theme(library, theme, MENU_POPUPSUBMENU, MSM_NORMAL, arrow_rect) {
            canvas.draw_control(DFC_MENU, DFCS_MENUARROW, arrow_rect);
        }
        canvas.finish()
    }

    pub(super) fn load() -> ThemeAssets {
        let library = UxTheme::load();
        // SAFETY: `GetDC(0)` asks for the screen DC and has no other inputs.
        let screen = unsafe { GetDC(0) };
        // SAFETY: `OpenThemeData` accepts a null window and a static menu class.
        let theme = match (&library, screen) {
            (Some(library), screen) if screen != 0 => {
                unsafe { (library.open)(0, MENU_CLASS.as_ptr()) }
            }
            _ => 0,
        };

        let hover = hover_color(screen, library.as_ref(), theme);
        let assets = ThemeAssets {
            check_tile: tile(
                screen,
                library.as_ref(),
                theme,
                TILE_BG_NORMAL,
                MC_CHECKMARKNORMAL,
                DFCS_MENUCHECK,
            ),
            check_tile_hot: tile(
                screen,
                library.as_ref(),
                theme,
                TILE_BG_HOT,
                MC_CHECKMARKNORMAL,
                DFCS_MENUCHECK,
            ),
            radio_tile: tile(
                screen,
                library.as_ref(),
                theme,
                TILE_BG_NORMAL,
                MC_BULLETNORMAL,
                DFCS_MENUBULLET,
            ),
            radio_tile_hot: tile(
                screen,
                library.as_ref(),
                theme,
                TILE_BG_HOT,
                MC_BULLETNORMAL,
                DFCS_MENUBULLET,
            ),
            arrow: arrow(screen, library.as_ref(), theme, false, hover),
            arrow_hot: arrow(screen, library.as_ref(), theme, true, hover),
            hover: Color::from_rgb_u8(hover[0], hover[1], hover[2]),
            gutter_hover: Color::from_rgb_u8(
                TILE_BG_NORMAL[0],
                TILE_BG_NORMAL[1],
                TILE_BG_NORMAL[2],
            ),
        };

        if let Some(library) = &library {
            if theme != 0 {
                // SAFETY: `theme` came from `OpenThemeData`.
                unsafe {
                    (library.close)(theme);
                }
            }
            // SAFETY: `library.module` came from `LoadLibraryW`.
            unsafe {
                FreeLibrary(library.module);
            }
        }
        if screen != 0 {
            // SAFETY: `screen` came from `GetDC(0)`.
            unsafe {
                ReleaseDC(0, screen);
            }
        }
        assets
    }
}

