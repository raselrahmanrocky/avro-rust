//! Renders the "Customize Avro Keyboard" dialog to PNG files, with no display
//! and no window.
//!
//! The dialog is the one part of the shell a person can only judge by eye, and
//! the text service links this crate and must not carry a windowing toolkit
//! (`docs/DECISIONS.md` R-D46), so there is nowhere for it to open here. This
//! example is therefore the visual test: it drives Slint's minimal software
//! renderer over a buffer in memory and writes the pixels out, so every page of
//! `ui/settings.slint` can be checked on any machine, including CI, where no
//! window can be opened at all.
//!
//! ```text
//! cargo run -p avro-ui --features settings-shot --example settings_shot -- \
//!     --out target/settings-shot/smoke.png --tab all
//! ```
//!
//! One PNG is written per page, plus a montage of every page side by side. Each
//! file is reported with its path, its pixel size and its distinct-colour
//! count; a page that came out blank is a warning on stderr, not a silent pass.

// The generated window's properties are the `.slint` file's, not this crate's:
// documenting them here would duplicate the design and could drift from it.
#![allow(missing_docs)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use tiny_skia::Pixmap;

// The build script compiles `ui/settings.slint` to this file. `include_modules!`
// is deliberately not used: it reads `SLINT_INCLUDE_GENERATED`, which points at
// the Top Bar's generated file whenever the `topbar` feature is also on.
include!(concat!(env!("OUT_DIR"), "/settings.rs"));

/// The number of pages `ui/settings.slint` draws.
const PAGES: i32 = 7;

/// How few distinct colours make a render suspicious enough to warn about.
const MINIMUM_COLOURS: usize = 8;

/// The largest scale factor accepted, so a typo cannot ask for a giant buffer.
const LARGEST_SCALE: f32 = 8.0;

/// The gap between montage panels, in logical pixels.
const MONTAGE_GAP: f32 = 8.0;

/// The widest montage, in physical pixels, before the panels wrap onto a row.
const MONTAGE_LIMIT: u32 = 8000;

/// The colour of the 1 px frame drawn around each montage panel.
const FRAME_COLOUR: [u8; 4] = [0x5a, 0x5a, 0x5a, 0xff];

/// The colour the montage's gaps are painted in.
const GAP_COLOUR: [u8; 4] = [0xff, 0xff, 0xff, 0xff];

/// The command line's grammar, printed when it is not understood.
const USAGE: &str = "usage: settings_shot [--out <path-or-directory>] [--tab <0..6|all>] \
    [--scale <1.0>] [--scroll-y <pixels>]";

/// A Slint platform whose only window is the buffer the renderer writes into.
struct InMemoryPlatform {
    /// The window every component is created on.
    window: Rc<MinimalSoftwareWindow>,
}

impl Platform for InMemoryPlatform {
    /// Hands the example's one window to the component Slint is creating.
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }
}

/// Which pages a run renders.
enum Pages {
    /// Every page, plus the montage that shows them side by side.
    All,
    /// A single page, by its index in the sidebar.
    One(i32),
}

impl Pages {
    /// Reads `--tab`: one page's index, or `all` for every page.
    fn parse(value: &str) -> Result<Self, String> {
        if value == "all" {
            return Ok(Self::All);
        }
        let last = PAGES - 1;
        let tab: i32 = value
            .parse()
            .map_err(|_| format!("--tab needs a page from 0 to {last}, or all, not {value}"))?;
        if (0..PAGES).contains(&tab) {
            Ok(Self::One(tab))
        } else {
            Err(format!("--tab needs a page from 0 to {last}, not {tab}"))
        }
    }
}

/// What the command line asked for.
struct Options {
    /// Where the PNG files are written: a directory, or the first file's path.
    out: PathBuf,
    /// Which pages are rendered.
    pages: Pages,
    /// How many physical pixels one logical pixel becomes.
    scale: f32,
    /// How far down the page is scrolled before the picture is taken.
    scroll_y: f32,
}

impl Options {
    /// Reads the three optional flags out of the argument list.
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut out = PathBuf::from("target/settings-shot/settings.png");
        let mut pages = Pages::All;
        let mut scale = 1.0;
        let mut scroll_y = 0.0;
        while let Some(flag) = args.next() {
            let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
            match flag.as_str() {
                "--out" => out = PathBuf::from(value),
                "--tab" => pages = Pages::parse(&value)?,
                "--scale" => scale = parse_scale(&value)?,
                "--scroll-y" => {
                    scroll_y = value
                        .parse::<f32>()
                        .map_err(|_| format!("--scroll-y needs a number, not {value}"))?;
                    if !scroll_y.is_finite() || scroll_y < 0.0 {
                        return Err(format!(
                            "--scroll-y needs a non-negative number, not {value}"
                        ));
                    }
                }
                unknown => return Err(format!("unknown flag {unknown}")),
            }
        }
        Ok(Self {
            out,
            pages,
            scale,
            scroll_y,
        })
    }

    /// The pages this run renders, in the sidebar's order.
    fn tabs(&self) -> Vec<i32> {
        match self.pages {
            Pages::All => (0..PAGES).collect(),
            Pages::One(tab) => vec![tab],
        }
    }

    /// Renders the pages asked for, writes them, and reports every file.
    fn run(&self) -> Result<(), Box<dyn std::error::Error>> {
        let (directory, stem) = split_out(&self.out);
        std::fs::create_dir_all(&directory)?;

        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let platform = InMemoryPlatform {
            window: window.clone(),
        };
        slint::platform::set_platform(Box::new(platform))
            .map_err(|_| "a Slint platform is already installed")?;
        let ui = SettingsWindow::new()?;
        ui.show()?;
        size_window(&ui, self.scale);

        let mut panels = Vec::new();
        for tab in self.tabs() {
            let panel = render_page(&ui, &window, tab, self.scroll_y)?;
            write_and_report(&directory.join(format!("{stem}-tab{tab}.png")), &panel)?;
            panels.push(panel);
        }
        if matches!(self.pages, Pages::All) {
            let all = montage(&panels, self.scale)?;
            write_and_report(&directory.join(format!("{stem}-all.png")), &all)?;
        }
        Ok(())
    }
}

/// Reads `--scale`, the factor the dialog's design size is multiplied by.
fn parse_scale(value: &str) -> Result<f32, String> {
    let scale: f32 = value
        .parse()
        .map_err(|_| format!("--scale needs a number, not {value}"))?;
    if scale.is_finite() && scale > 0.0 && scale <= LARGEST_SCALE {
        Ok(scale)
    } else {
        Err(format!(
            "--scale needs a factor above 0 and at most {LARGEST_SCALE}, not {value}"
        ))
    }
}

/// The dialog's design size in logical pixels.
///
/// Slint reports a window's size only after a platform has given it one, and
/// there is no platform here, so the component exports the two numbers the
/// `.slint` file lays its board out in instead.
fn design_size(ui: &SettingsWindow) -> (f32, f32) {
    (ui.get_design_width(), ui.get_design_height())
}

/// Sizes the window to the dialog's design size times the scale factor.
fn size_window(ui: &SettingsWindow, scale: f32) {
    let (design_width, design_height) = design_size(ui);
    let width = (design_width * scale).round().max(1.0) as u32;
    let height = (design_height * scale).round().max(1.0) as u32;
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
    ui.window()
        .set_size(slint::PhysicalSize::new(width, height));
}

/// Renders one page of the dialog into premultiplied RGBA pixels.
fn render_page(
    ui: &SettingsWindow,
    window: &MinimalSoftwareWindow,
    tab: i32,
    scroll_y: f32,
) -> Result<Pixmap, Box<dyn std::error::Error>> {
    ui.set_active_tab(tab);
    ui.window().request_redraw();
    let size = window.size();
    let stride = size.width as usize;
    let mut pixels = vec![PremultipliedRgbaColor::default(); stride * size.height as usize];
    let drew = window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, stride);
    });
    if !drew {
        return Err("the software renderer did not redraw after request_redraw()".into());
    }
    if scroll_y > 0.0 {
        // The first draw resolves the layout; a wheel event inside the content
        // column then scrolls the page the way a user's wheel would.
        window.dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(420.0, 200.0),
            delta_x: 0.0,
            delta_y: -scroll_y,
        });
        window.request_redraw();
        let drew = window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, stride);
        });
        if !drew {
            return Err("the software renderer did not redraw after scrolling".into());
        }
    }
    pixels_to_pixmap(&pixels, size.width, size.height)
}

/// Turns the renderer's pixels into a pixmap that can be written as a PNG.
///
/// The software renderer writes premultiplied RGBA8 in the order tiny-skia's
/// pixmaps expect, so the bytes are copied across unchanged.
fn pixels_to_pixmap(
    pixels: &[PremultipliedRgbaColor],
    width: u32,
    height: u32,
) -> Result<Pixmap, Box<dyn std::error::Error>> {
    let mut pixmap = Pixmap::new(width, height).ok_or("the render has no size")?;
    for (pixel, target) in pixels.iter().zip(pixmap.data_mut().chunks_exact_mut(4)) {
        target.copy_from_slice(&[pixel.red, pixel.green, pixel.blue, pixel.alpha]);
    }
    Ok(pixmap)
}

/// Writes one image, then prints its size and warns when it looks blank.
fn write_and_report(path: &Path, pixmap: &Pixmap) -> Result<(), Box<dyn std::error::Error>> {
    pixmap.save_png(path)?;
    let colours = distinct_colours(pixmap);
    println!(
        "{}: {}x{}, {colours} distinct colours",
        path.display(),
        pixmap.width(),
        pixmap.height()
    );
    if colours < MINIMUM_COLOURS {
        eprintln!(
            "WARNING: render is uniform: {} has only {colours} distinct colours",
            path.display()
        );
    }
    Ok(())
}

/// Counts the distinct RGBA colours a pixmap contains.
fn distinct_colours(pixmap: &Pixmap) -> usize {
    let colours: HashSet<[u8; 4]> = pixmap
        .data()
        .chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
        .collect();
    colours.len()
}

/// Draws every rendered page side by side into one image.
///
/// A reviewer who has to open seven files to check seven pages will stop after
/// the second, so the run also produces this sheet: one row while it fits, a
/// grid after that, with a gap and a frame between the panels.
fn montage(panels: &[Pixmap], scale: f32) -> Result<Pixmap, Box<dyn std::error::Error>> {
    let gap = (MONTAGE_GAP * scale).round().max(1.0) as u32;
    let panel_width = panels.iter().map(Pixmap::width).max().unwrap_or(0);
    let panel_height = panels.iter().map(Pixmap::height).max().unwrap_or(0);
    // The frame is one pixel on every side, so a cell is two pixels wider and
    // taller than the panel it holds.
    let (cell_width, cell_height) = (panel_width + 2, panel_height + 2);
    let columns = (MONTAGE_LIMIT / cell_width).clamp(1, panels.len().max(1) as u32);
    let rows = (panels.len() as u32).div_ceil(columns);
    let width = gap * 2 + columns * cell_width + (columns - 1) * gap;
    let height = gap * 2 + rows * cell_height + (rows - 1) * gap;

    let mut sheet = Pixmap::new(width, height).ok_or("the montage has no size")?;
    fill_rect(&mut sheet, 0, 0, width, height, GAP_COLOUR);
    for (index, panel) in panels.iter().enumerate() {
        let column = index as u32 % columns;
        let row = index as u32 / columns;
        let x = gap + column * (cell_width + gap);
        let y = gap + row * (cell_height + gap);
        fill_rect(&mut sheet, x, y, cell_width, cell_height, FRAME_COLOUR);
        blit(&mut sheet, x + 1, y + 1, panel);
    }
    Ok(sheet)
}

/// Paints an opaque rectangle into a pixmap, clipped to the pixmap.
fn fill_rect(pixmap: &mut Pixmap, x: u32, y: u32, width: u32, height: u32, colour: [u8; 4]) {
    let (stride, canvas_height) = (pixmap.width() as usize, pixmap.height());
    let columns = (width as usize).min(stride - x as usize);
    let data = pixmap.data_mut();
    for row in y..(y + height).min(canvas_height) {
        let start = (row as usize * stride + x as usize) * 4;
        for pixel in data[start..start + columns * 4].chunks_exact_mut(4) {
            pixel.copy_from_slice(&colour);
        }
    }
}

/// Copies one panel into a pixmap at the given offset, clipped to the pixmap.
fn blit(pixmap: &mut Pixmap, x: u32, y: u32, panel: &Pixmap) {
    let (stride, canvas_height) = (pixmap.width() as usize, pixmap.height());
    let panel_stride = panel.width() as usize * 4;
    let count = (panel.width() as usize).min(stride - x as usize) * 4;
    let data = pixmap.data_mut();
    for row in 0..panel.height().min(canvas_height - y) {
        let target = ((y + row) as usize * stride + x as usize) * 4;
        let source = row as usize * panel_stride;
        data[target..target + count].copy_from_slice(&panel.data()[source..source + count]);
    }
}

/// Splits `--out` into the directory to write in and the file-name stem.
///
/// A path that names an existing directory, or that ends in a separator, is a
/// directory and the files are named `settings*` inside it. Anything else names
/// the first file, whose stem the other files borrow.
fn split_out(out: &Path) -> (PathBuf, String) {
    let text = out.to_string_lossy();
    if text.ends_with('/') || text.ends_with('\\') || out.is_dir() {
        return (out.to_path_buf(), String::from("settings"));
    }
    let directory = match out.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let stem = out
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| String::from("settings"));
    (directory, stem)
}

/// Runs the example, printing a failure as a message rather than as a panic.
fn main() -> std::process::ExitCode {
    match run_command_line() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("settings_shot: {problem}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Parses the command line and renders what it asked for.
fn run_command_line() -> Result<(), Box<dyn std::error::Error>> {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(problem) => return Err(format!("{problem}\n\n{USAGE}").into()),
    };
    options.run()
}
