//! The floating Top Bar window (`docs/DECISIONS.md` R-D46, R-D47).
//!
//! This module is the Slint half: it owns the generated `AvroTopBar` window, the
//! loaded skin and the pixels it has rasterised, and it translates between them
//! and [`crate::topbar_state::TopBarState`], which is where every *decision*
//! lives. A shell that only wants the state does not need this feature at all.
//!
//! Two rules shape the controller:
//!
//! * **The bar's geometry is the skin's.** The window's size, the backdrop, every
//!   control's draw rect, its hit rect and its picture all come from the loaded
//!   skin (`docs/SKIN_FORMAT.md` §3.7). Nothing here knows that the default skin
//!   is 285×30; that number exists only as the built-in model's default.
//! * **Every picture is rasterised at the device scale and handed over.** The bar
//!   never lets Slint resize an image, because a stretched bitmap is how a
//!   pixel-exact skin goes soft on a 150 % monitor.
//!
//! A skin that fails to load costs one line on stderr and nothing else: the
//! built-in artwork stays, and the bar is never blank (R-D47).

#![allow(missing_docs)]
use crate::skin::{
    AssetRef, Assets, CacheKey, Limits, RenderCache, RgbaImage, SkinEntry, SkinError, SkinFormat,
    SkinId, State, discover, resolve,
};
use crate::topbar_position::{self, BarPosition, TopBarSettings};
use crate::topbar_state::{LAYOUTS, TopBarState};
use slint::{ComponentHandle, Image, PhysicalPosition, SharedPixelBuffer, SharedString};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
mod generated {
    //! The window Slint generates from `ui/topbar.slint`.    
    //!    
    //! The module is `allow`ed for missing docs because the properties are the    
    //! `.slint` file's, not this crate's: documenting them here would duplicate    
    //! the design and could drift from it.
    slint::include_modules!();
}

pub use generated::{AvroTopBar, BarControl, SkinPicker, SkinRow};
/// The nine ids, in the bar's own order.
const CONTROL_IDS: [&str; 9] = crate::skin::BUTTON_IDS;

/// The shell's handler for the layout row's context menu.
///
/// One action name and the layout it was invoked on, so it is named here rather
/// than repeated as a nested `Box<dyn Fn(&str, &str)>` inside the controller's
/// field type.
type LayoutCommands = RefCell<Option<Box<dyn Fn(&str, &str)>>>;

/// Whether the bar is busy, for the fade (`docs/DECISIONS.md` R-D53).
///
/// The pointer over the bar's row and an open menu are two independent facts, and
/// either one makes the bar active, so both are kept here and the alpha is
/// recomputed from the pair.
#[derive(Debug, Clone, Copy, Default)]
struct Activity {
    /// The pointer is over the bar's own row.
    hovered: bool,
    /// A popup menu is open.
    menu: bool,
}

impl Activity {
    /// Whether the bar should be fully opaque.
    fn active(self) -> bool {
        self.hovered || self.menu
    }
}

/// Puts the bar's current opacity onto the window (`docs/DECISIONS.md` R-D53).
///
/// The alpha is computed from what the window is showing — the setting and the
/// current activity — so there is one place that decides it and no call site can
/// disagree. A platform that cannot fade the bar ignores this; see
/// [`crate::topbar_transparency`].
fn apply_alpha(ui: &AvroTopBar, activity: Activity) -> bool {
    let percent = u8::try_from(ui.get_transparency_percent())
        .unwrap_or(80)
        .min(100);
    let alpha = crate::topbar_transparency::alpha_for_state(
        activity.active(),
        ui.get_semi_transparent(),
        percent,
    );
    crate::topbar_transparency::apply(alpha)
}

/// How many times the fade retries while the native window is still being made.
///
/// A window is not created until the platform maps it, and a slow skin load can
/// postpone that past any single delay; 20 tries at 200 ms is four seconds, which
/// is far longer than a first frame takes and still bounded.
const ALPHA_TRIES: u8 = 20;

/// Applies the fade now, and keeps trying while there is no window to apply it to.
///
/// This is what makes the bar open already faded instead of staying opaque until
/// the pointer happens to move: the native handle does not exist during the
/// component's construction, so the call there can only fail.
fn apply_alpha_until_ready(weak: slint::Weak<AvroTopBar>, tries: u8) {
    if tries == 0 {
        return;
    }
    slint::Timer::single_shot(Duration::from_millis(200), move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let activity = Activity {
            hovered: false,
            menu: ui.get_open_menu() != 0,
        };
        if !apply_alpha(&ui, activity) {
            apply_alpha_until_ready(ui.as_weak(), tries - 1);
        }
    });
}

/// The tooltip a control shows while the pointer is over it.
///
/// The sentences are the original's own, read out of its binary
/// (`docs/REVERSE_ENGINEERING.md` §3): `Drag to move TopBar.`, `Click for menu.`,
/// `Click here to start Bangla typing`, `View current keyboard layout with
/// Layout Viewer.`, `Click and type Bangla with Avro Mouse (onscreen Bangla
/// keyboard).` and `Help menu`. The rest follow its wording because the original
/// builds those hints from its own strings, which the extraction could not
/// attribute to a button.
///
/// `bangla` is the current mode, which is what makes the mode button's hint say
/// what clicking it will do rather than what it is.
#[must_use]
pub fn hint_for(id: &str, bangla: bool) -> &'static str {
    match id {
        "avro-icon" => "Drag to move TopBar. Click for menu.",
        "keyboard-mode" if bangla => "Click to switch to English",
        "keyboard-mode" => "Click here to start Bangla typing",
        "keyboard-layout" => "Select keyboard layout.",
        "layout-viewer" => "View current keyboard layout with Layout Viewer.",
        "avro-mouse" => "Click and type Bangla with Avro Mouse (onscreen Bangla keyboard).",
        "tools" => "Tools and settings menu.",
        "web" => "Avro Keyboard on the web.",
        "help" => "Help menu",
        _ => "Exit Avro Keyboard.",
    }
}
/// Where the bar's settings are written, and what it last wrote.
///
///
/// The whole record is kept, not just the position: a drag writes a file that
/// also holds the skin choice, and the merge in
/// [`topbar_position::save`] is what makes one write keep the other.
struct PositionStore {
    path: Option<std::path::PathBuf>,
    saved: RefCell<TopBarSettings>,
}
impl PositionStore {
    fn new() -> Self {
        // `settings_file` and not `settings_path`: it honours `AVRO_SETTINGS`,
        // which exists so a harness — or a run against a scratch profile — never
        // writes the real one. Reading the override and then writing the real
        // file anyway is the defect this line used to have.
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
    /// Records the chosen skin by file stem, reporting a failed write.    
    ///    
    /// The bar is already drawing the skin when this runs, so a failure is not    
    /// fatal — but it means the choice will not survive a restart, which the    
    /// caller prints rather than swallowing.
    fn save_skin(&self, skin: Option<&str>) -> Result<(), String> {
        let skin = skin.map(str::to_owned);
        if self.saved.borrow().skin == skin {
            return Ok(());
        }
        self.saved.borrow_mut().skin = skin;
        self.write()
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
/// What the bar is drawing: a skin from disk, or the built-in artwork.
struct LoadedSkin {
    /// `None` means the built-in artwork, which is drawn from the `.slint`    
    /// file's own defaults.
    assets: Option<Rc<Assets>>,
    id: SkinId,
    bar: (u32, u32),
    /// The scale the model's pictures were rasterised at.
    scale: u32,
    /// The state each control is drawn in.
    states: HashMap<String, State>,
    /// The pictures, by skin/asset/label/state/scale.
    cache: RenderCache,
    /// How many times a picture had to be rasterised.
    renders: u32,
    /// Whether the mode button is showing বাংলা.    
    ///    
    /// The label is part of the picture's identity, so a toggle re-renders the    
    /// tile rather than relabelling one.
    bangla: bool,
}
impl LoadedSkin {
    /// A scale-rounded value: `ceil(device_scale)`, never a fraction.    
    ///    
    /// The contract in `docs/SKIN_FORMAT.md` §4 allows an integer scale only:    
    /// a fractional render would need a resample, which is the one thing the    
    /// rasteriser must not do.
    fn scale_of(window: &slint::Window) -> u32 {
        let factor = window.scale_factor();
        let clamped = if factor.is_finite() && factor > 0.0 {
            factor
        } else {
            1.0
        };
        (clamped.ceil() as u32).max(1)
    }
}
/// The bar's window and the state it shows.
pub struct AvroTopBarController {
    ui: AvroTopBar,
    state: Rc<RefCell<TopBarState>>,
    skin: Rc<RefCell<LoadedSkin>>,
    /// The bar's model, owned here so one control can be repainted by itself.
    model: Rc<slint::VecModel<BarControl>>,
    /// The settings file, and the record this session last wrote.
    settings: Rc<PositionStore>,
    /// The skins found on disk: the picker's rows and the resolver's input.
    entries: RefCell<Vec<SkinEntry>>,
    /// The picker window, created the first time it is asked for.
    picker: RefCell<Option<SkinPicker>>,
    /// The sentence the picker shows as a disabled row, or empty.
    notice: Rc<RefCell<String>>,
    /// Rendered previews, by skin id and scale.
    previews: RefCell<PreviewCache>,
    /// The `.slint` file's own model: the compiled-in bar.    
    ///    
    /// Captured once at startup, because it is the fallback the built-in path    
    /// restores — a bar that was showing a skin and is asked for the built-in one    
    /// must get the compiled-in artwork back, not the last skin's pictures.
    builtin_controls: slint::ModelRc<BarControl>,
    /// The compiled-in backdrop, kept for the same reason.
    builtin_backdrop: Image,
    /// The shell's handler for the layout row context menu.
    ///
    /// It is a cell rather than a plain closure because the callback is wired
    /// when the window is created and the shell binds its handler afterwards,
    /// like every other shell-facing hook on this controller.
    layout_commands: Rc<LayoutCommands>,
    limits: Limits,
}
impl AvroTopBarController {
    /// Creates the window, loads a skin and wires the parts that need no session:    
    /// the drag handle, the menus and the exit button.    
    ///    
    /// A skin is chosen in two ways, in this order: the `AVRO_SKIN` environment    
    /// variable names a file directly (a development affordance, replaced by the    
    /// picker in Phase 8), otherwise the stored choice is resolved against the    
    /// skin directories. Either way a failure is one `eprintln!` line and the    
    /// built-in artwork.    
    ///    
    /// # Errors    
    ///    
    /// [`slint::PlatformError`] when no window backend is available, which is    
    /// what a headless machine answers.
    pub fn new() -> Result<Self, slint::PlatformError> {
        let ui = AvroTopBar::new()?;
        let state = Rc::new(RefCell::new(TopBarState::new()));
        let limits = Limits::default();
        let positions = Rc::new(PositionStore::new());
        let settings = positions.settings();
        if let Some(position) = settings.position {
            ui.window()
                .set_position(PhysicalPosition::new(position.x, position.y.max(0)));
        }
        let entries = discover().entries;
        let scale = LoadedSkin::scale_of(ui.window());
        let (loaded, notice) = load_skin(scale, &limits, &settings, &entries);
        let skin = Rc::new(RefCell::new(loaded));
        // The model the window owns and the controller edits. It starts as a
        // copy of the `.slint` defaults, which is what the built-in path restores.
        let builtin_controls = ui.get_controls();
        let builtin_backdrop = ui.get_backdrop();
        let model = Rc::new(slint::VecModel::from({
            use slint::Model as _;
            builtin_controls.iter().collect::<Vec<BarControl>>()
        }));
        ui.set_controls(slint::ModelRc::from(Rc::clone(&model)));
        // The layout menu is the installed files, not a constant list
        // (`docs/REVERSE_ENGINEERING.md` §3a).
        let layouts = discover_layouts();
        // The installed files split into the menu's two submenus; the built-in
        // phonetic mode keeps its own row and is not part of either group.
        let (bangla_layouts, other_layouts) = group_layouts(layouts.get(1..).unwrap_or_default());
        ui.set_layouts(slint::ModelRc::from(Rc::new(slint::VecModel::from(
            layouts
                .into_iter()
                .map(slint::SharedString::from)
                .collect::<Vec<_>>(),
        ))));
        ui.set_bangla_layouts(slint::ModelRc::from(Rc::new(slint::VecModel::from(
            bangla_layouts
                .into_iter()
                .map(slint::SharedString::from)
                .collect::<Vec<_>>(),
        ))));
        ui.set_other_layouts(slint::ModelRc::from(Rc::new(slint::VecModel::from(
            other_layouts
                .into_iter()
                .map(slint::SharedString::from)
                .collect::<Vec<_>>(),
        ))));
        let controller = Self {
            ui,
            state,
            skin,
            model,
            settings: Rc::clone(&positions),
            entries: RefCell::new(entries),
            picker: RefCell::new(None),
            notice: Rc::new(RefCell::new(notice)),
            previews: RefCell::new(PreviewCache::new()),
            builtin_controls,
            builtin_backdrop,
            layout_commands: Rc::new(RefCell::new(None)),
            limits,
        };
        controller.install_skin();
        controller.wire_drag(&positions);
        controller.wire_controls();
        // The bar starts idle, so the fade must be in place before the first
        // frame rather than waiting for the pointer to arrive and leave (R-D53).
        controller.refresh_transparency();
        // ...and again as soon as the window exists, because it does not until
        // the platform maps it, so the call above can only fail.
        apply_alpha_until_ready(controller.ui.as_weak(), ALPHA_TRIES);
        controller.push_state();
        controller.watch_scale();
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
    /// Replaces the state wholesale and repaints.
    pub fn set_state(&self, state: TopBarState) {
        *self.state.borrow_mut() = state;
        self.push_state();
    }
    /// The bar's logical size, as the loaded skin declares it.
    #[must_use]
    pub fn bar_size(&self) -> (u32, u32) {
        self.skin.borrow().bar
    }
    /// The cache counters: hits, misses, and pictures rasterised.    
    ///    
    /// The sharpness tests print these, because a cache that misses every time    
    /// looks exactly like a working one until someone counts.
    #[must_use]
    pub fn cache_stats(&self) -> (u64, u64, u32) {
        let skin = self.skin.borrow();
        (skin.cache.hits(), skin.cache.misses(), skin.renders)
    }
    /// Rasterises everything again at the window's current scale.    
    ///    
    /// **Why a poll and not an event.** Slint 1.17 has no application-level hook    
    /// for `ScaleFactorChanged`: the enum variant exists in    
    /// `slint::platform::WindowEvent`, but only the backend's own tests dispatch    
    /// it, and an app cannot subscribe. Polling the window's `scale_factor()` is    
    /// therefore the supported way to notice the change, not a temporary hack —    
    /// four times a second, and it costs two float comparisons unless the factor    
    /// actually moved.
    pub fn refresh_scale(&self) {
        let scale = LoadedSkin::scale_of(self.ui.window());
        if scale == self.skin.borrow().scale {
            return;
        }
        self.skin.borrow_mut().scale = scale;
        self.install_skin();
    }
    /// Re-renders on a scale change: the timer keeps the window honest without    
    /// the bar owning a frame loop of its own.
    fn watch_scale(&self) {
        let weak = self.ui.as_weak();
        let skin = Rc::clone(&self.skin);
        let model = Rc::clone(&self.model);
        let limits = self.limits;
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(400),
            move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let scale = LoadedSkin::scale_of(ui.window());
                if scale == skin.borrow().scale {
                    return;
                }
                skin.borrow_mut().scale = scale;
                let built = build_model(&skin, &limits, scale);
                apply_model(&ui, &model, built);
            },
        );
        std::mem::forget(timer);
    }
    /// Pushes the loaded skin's geometry and pictures into the window.
    fn install_skin(&self) {
        self.skin.borrow_mut().cache.clear();
        // No skin means the **compiled-in** bar, and its artwork lives in the
        // `.slint` file's default model: the nine controls with their
        // `@image-url` SVGs and the 285×30 backdrop. Pushing a model built from
        // `assets: None` would overwrite all of that with empty rows and leave a
        // bar with a word and no buttons — so the built-in path resets only the
        // numbers, and leaves `controls` and `backdrop` to their defaults.
        if self.skin.borrow().assets.is_none() {
            self.ui.set_bar_width(285.0);
            self.ui.set_bar_height(30.0);
            self.ui.set_mode_shows_text(true);
            self.ui.set_mode_x(35.0);
            self.ui.set_mode_y(0.0);
            self.ui.set_mode_width(55.0);
            self.ui.set_mode_height(22.0);
            // And the artwork: the model captured from the `.slint` defaults at
            // startup, so a bar that had been showing a skin and is asked for the
            // built-in one gets the built-in one back rather than the last skin's
            // pictures.
            self.ui.set_controls(self.builtin_controls.clone());
            self.ui.set_backdrop(self.builtin_backdrop.clone());
            return;
        }
        let scale = self.skin.borrow().scale;
        let built = build_model(&self.skin, &self.limits, scale);
        apply_model(&self.ui, &self.model, built);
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
    /// Wires the nine controls' states and clicks.    
    ///    
    /// The behaviour is per id — this is the one place that knows what a button    
    /// *does* — while the geometry and the pictures are the skin's.
    fn wire_controls(&self) {
        // Hover and press: re-rasterise the state's picture, nothing else.
        let weak = self.ui.as_weak();
        let skin = Rc::clone(&self.skin);
        let model = Rc::clone(&self.model);
        let bar_state = Rc::clone(&self.state);
        let limits = self.limits;
        self.ui.on_control_state(move |id, state| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let id = id.to_string();
            let state = match state {
                2 => State::Down,
                1 => State::Over,
                _ => State::Normal,
            };
            // The hint belongs to the control under the pointer, and only while
            // the pointer is over it: a press keeps it because `Down` never
            // arrives without `Over` first (R-D51).
            let showing = state != State::Normal;
            if ui.get_show_hint() != showing {
                ui.set_show_hint(showing);
            }
            if showing {
                let bangla = bar_state.borrow().is_bangla;
                ui.set_hint(SharedString::from(hint_for(&id, bangla)));
            }
            let scale = skin.borrow().scale;
            let Some(row) = control_row(&skin, &limits, &id, state, scale) else {
                return;
            };
            skin.borrow_mut().states.insert(id, state);
            set_row(&model, row);
        });
        // A left click does what the icon names.
        let weak = self.ui.as_weak();
        let state = Rc::clone(&self.state);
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
                "exit" => {
                    let open = ui.get_open_menu() == 7;
                    ui.set_open_menu(if open { 0 } else { 7 });
                }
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

        // The fade: the pointer entering or leaving the bar, and a menu opening
        // or closing, are the only two things that change whether it is active.
        let activity = Rc::new(Cell::new(Activity::default()));
        {
            let weak = self.ui.as_weak();
            let activity = Rc::clone(&activity);
            self.ui.on_hover_changed(move |hovered| {
                let mut now = activity.get();
                now.hovered = hovered;
                activity.set(now);
                if let Some(ui) = weak.upgrade() {
                    apply_alpha(&ui, now);
                }
            });
        }
        let weak = self.ui.as_weak();
        let activity = Rc::clone(&activity);
        self.ui.on_menu_changed(move |open| {
            let mut now = activity.get();
            now.menu = open;
            activity.set(now);
            if let Some(ui) = weak.upgrade() {
                apply_alpha(&ui, now);
            }
        });
    }
    /// Copies the state into the Slint properties, and re-renders the mode    
    /// button because its picture depends on the label.
    fn push_state(&self) {
        let state = self.state.borrow().clone();
        let changed = self.ui.get_is_bangla() != state.is_bangla;
        self.ui.set_is_bangla(state.is_bangla);
        self.ui
            .set_active_layout(SharedString::from(state.active_layout.as_str()));
        self.ui.set_output_unicode(state.output_unicode);
        self.ui.set_ignore_capslock(state.ignore_capslock);
        // The mode button's picture depends on the label, so a toggle is a
        // re-render, not a relabel: the tile for বাংলা is a different picture.
        self.skin.borrow_mut().bangla = state.is_bangla;
        if changed && self.skin.borrow().assets.is_some() {
            let scale = self.skin.borrow().scale;
            let built = build_model(&self.skin, &self.limits, scale);
            apply_model(&self.ui, &self.model, built);
        }
    }
    /// Wires the picker: the Tools menu opens it, and a row selects a skin.    
    ///    
    /// This is the shell interface, in the style of    
    /// [`bind_session_callbacks`](Self::bind_session_callbacks): a shell calls it    
    /// once and never learns about timers, pending queues or window lifetimes.    
    /// The controller owns the picker window because it owns the previews — they    
    /// must come from the same rasteriser as the bar, and crossing a boundary to    
    /// get them would be a second implementation.    
    ///    
    /// The `Rc` is the receiver because both callbacks outlive this call: the    
    /// menu's request opens the window, the window's row applies the skin, and    
    /// each one needs a handle on the controller itself.
    pub fn bind_picker(self: &Rc<Self>) {
        let this = Rc::clone(self);
        let weak = self.ui.as_weak();
        self.ui.on_skin_picker_requested(move || {
            // Close the menu first: the picker is the window the user is looking
            // at, and a menu left open behind it would be an odd state to return
            // to.
            if let Some(ui) = weak.upgrade() {
                ui.set_open_menu(0);
            }
            this.open_picker();
        });
    }
    /// Pushes the Settings dialog's options into the bar (`docs/DECISIONS.md`    
    /// R-D50).    
    ///    
    /// The dialog owns the record and the bar is a view of it, so this is where    
    /// the bar's option properties are written. A skin id names a discovered    
    /// skin, which is why it goes through [`Self::set_skin`] rather than being    
    /// loaded here: the picker and the dialog then share one resolution and one    
    /// persisted choice.
    pub fn apply_options(&self, options: &crate::settings_file::DialogSettings) {
        crate::shell_options::apply_to_bar(options, self);
    }

    /// Re-applies the fade after the settings changed its opacity (R-D53).
    ///
    /// The activity is whatever the window last reported, so this only has to
    /// recompute the alpha: a user who drags the transparency slider sees the
    /// bar change while it is idle, without moving the pointer.
    pub fn refresh_transparency(&self) {
        let activity = Activity {
            hovered: false,
            menu: self.ui.get_open_menu() != 0,
        };
        apply_alpha(&self.ui, activity);
    }
    /// Replaces the bar's skin, persisting the choice.    
    ///    
    /// The order matters: resolve and load **first**, so a failing skin leaves    
    /// the bar exactly as it was; then persist; then clear the cache, because a    
    /// picker session must not accumulate every skin's pixmaps; then push the new    
    /// size and model.    
    ///    
    /// `AVRO_SKIN` is never consulted here and never written: it is a startup    
    /// override, not a preference.
    pub fn set_skin(&self, id: &str) {
        let limits = self.limits;
        // A fresh scan: a skin copied into the folder while the bar ran is
        // selectable without a restart.
        let entries = discover().entries;
        let preference = self.settings.settings().preference;
        let choice = resolve(&entries, Some(id), preference, |entry| {
            load_file(&entry.path, &limits).map(|_| ())
        });
        // The list is stored by clone, not by move: `choice` still borrows it,
        // and twelve entries with their paths are cheap to copy.
        *self.entries.borrow_mut() = entries.clone();
        match choice {
            crate::skin::Choice::Skin {
                entry,
                notice: fallback,
            } => match load_file(&entry.path, &limits) {
                Ok(assets) => {
                    {
                        let mut skin = self.skin.borrow_mut();
                        skin.id = entry.id.clone();
                        skin.bar = assets.bar_size();
                        skin.assets = Some(Rc::new(assets));
                        skin.states.clear();
                        skin.cache.clear();
                    }
                    // A failed write must not fail the switch — the bar is
                    // already drawing the skin — but the user should know the
                    // choice will not survive a restart.
                    if let Err(error) = self.settings.save_skin(Some(entry.id.as_str())) {
                        eprintln!("Cannot save the skin choice: {error}");
                    }
                    let sentence = match fallback {
                        Some(notice) => {
                            let id = notice.id().to_string();
                            let reason = notice.reason();
                            format!("Using {id} instead: {reason}")
                        }
                        None => String::new(),
                    };
                    *self.notice.borrow_mut() = sentence.clone();
                    self.install_skin();
                    self.refresh_picker(Some(entry.id.as_str()), &sentence);
                }
                Err(error) => self.skin_failed(id, &error),
            },
            crate::skin::Choice::Builtin { notice } => match notice {
                Some(notice) => {
                    let error = crate::skin::SkinError::MissingAsset(notice.reason().to_owned());
                    let id = notice.id().to_string();
                    self.skin_failed(&id, &error);
                }
                None => self.skin_failed(id, &crate::skin::SkinError::NotASkin),
            },
        }
    }
    /// A skin that could not be applied: keep what is on screen, say why.    
    ///    
    /// The bar does **not** silently switch to the built-in art here: the user    
    /// already has a working skin, and replacing it with the built-in one would    
    /// punish a typo in the picker by changing what they were looking at.
    fn skin_failed(&self, id: &str, error: &crate::skin::SkinError) {
        let sentence = format!("Skin failed to load: {id}: {error}");
        eprintln!("{sentence}");
        *self.notice.borrow_mut() = sentence.clone();
        self.refresh_picker(Some(id), &sentence);
    }
    /// Opens the picker: create the window, fill it, then show it.    
    ///    
    /// The order is the whole point. [`refresh_picker`](Self::refresh_picker)    
    /// pushes into the window, so it has to exist first; and the window is shown    
    /// only once it holds its rows, so the first open is not an empty dialog.
    pub fn open_picker(self: &Rc<Self>) -> Option<()> {
        let mut slot = self.picker.borrow_mut();
        if slot.is_none() {
            let picker = match SkinPicker::new() {
                Ok(picker) => picker,
                Err(error) => {
                    // A picker that cannot open is a sentence, not a silent
                    // `None`: the user clicked a menu row and got nothing.
                    eprintln!("Cannot open the skin picker: {error}");
                    return None;
                }
            };
            let this = Rc::clone(self);
            picker.on_chosen(move |id| {
                this.set_skin(id.as_str());
            });
            let weak_picker = picker.as_weak();
            picker.on_dismissed(move || {
                if let Some(picker) = weak_picker.upgrade() {
                    let _ = picker.hide();
                }
            });
            *slot = Some(picker);
        }
        let picker = slot.as_ref()?.as_weak();
        drop(slot);
        let picker = picker.upgrade()?;
        // Fill before showing.
        let current = self.skin.borrow().id.to_string();
        let notice = self.notice.borrow().clone();
        self.refresh_picker(Some(current.as_str()), &notice);
        picker.show().ok()?;
        Some(())
    }
    /// Pushes the rows, the width and the previews into the picker window.
    fn refresh_picker(&self, selected: Option<&str>, notice: &str) {
        let weak = match self.picker.borrow().as_ref() {
            Some(picker) => picker.as_weak(),
            None => return,
        };
        let Some(picker) = weak.upgrade() else {
            return;
        };
        let scale = LoadedSkin::scale_of(picker.window());
        let built = self.picker_model(selected, scale, notice);
        picker.set_rows(slint::ModelRc::from(Rc::new(slint::VecModel::from(
            built.rows_slint(),
        ))));
        picker.set_notice(SharedString::from(notice));
        picker.set_picker_width(built.width as f32);
        picker.set_picker_height(built.height() as f32);
        picker.set_list_height(built.list_height as f32);
    }
    /// The picker's model for the current scan, current skin and a scale.    
    ///    
    /// Pure apart from the preview cache, so a test can assert exactly what the    
    /// window will be told — including the width the widest preview needs — with    
    /// no window at all.
    #[must_use]
    pub fn picker_model(&self, selected: Option<&str>, scale: u32, notice: &str) -> PickerModel {
        let entries = self.entries.borrow();
        let mut cache = self.previews.borrow_mut();
        PickerModel::build(&entries, selected, scale, &self.limits, notice, &mut cache)
    }
    /// The row list the picker would show, for `--report-skins` and tests.
    #[must_use]
    pub fn picker_rows(&self) -> Vec<PickerEntry> {
        let current = self.skin.borrow().id.to_string();
        picker_entries(&self.entries.borrow(), Some(current.as_str()))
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
    pub fn bind_menu_commands<F>(&self, on_command: F)
    where
        F: Fn(String) + 'static,
    {
        self.ui
            .on_menu_command(move |label| on_command(label.to_string()));
    }
    /// Answers the layout row's context menu: the action the user chose    
    /// (`Edit`, `Export`, `Check For Update`, `Read Description`, `Delete`) and    
    /// the layout it was invoked on.    
    ///    
    /// The bar does not act on any of the five itself. Editing and deleting a    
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
/// The skin a bar opens with: `AVRO_SKIN`, else the stored choice.
///
///
/// `AVRO_SKIN` is a **startup-only debug override**: it loads a file directly and
/// is never written to settings, because a development affordance must not become
/// a preference the user cannot see. The stored choice is resolved exactly as
/// Phase 2 does, notice and all.
fn load_skin(
    scale: u32,
    limits: &Limits,
    settings: &TopBarSettings,
    entries: &[SkinEntry],
) -> (LoadedSkin, String) {
    let mut loaded = LoadedSkin {
        assets: None,
        id: SkinId::new("<built-in>"),
        bar: (285, 30),
        scale,
        states: HashMap::new(),
        cache: RenderCache::new(),
        renders: 0,
        bangla: false,
    };
    if let Some(path) = std::env::var_os("AVRO_SKIN").filter(|value| !value.is_empty()) {
        let path = std::path::PathBuf::from(path);
        return match load_file(&path, limits) {
            Ok(assets) => {
                loaded.id = SkinId::new(
                    path.file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                        .unwrap_or_else(|| String::from("skin")),
                );
                loaded.bar = assets.bar_size();
                loaded.assets = Some(Rc::new(assets));
                (loaded, String::new())
            }
            Err(error) => {
                let sentence = format!("Skin failed to load: {}: {error}", path.display());
                eprintln!("{sentence}");
                (loaded, sentence)
            }
        };
    }
    let Some(chosen) = settings.skin.as_deref() else {
        // Nothing chosen is not a failure: it is the built-in bar, silently.
        return (loaded, String::new());
    };
    let choice = resolve(entries, Some(chosen), settings.preference, |entry| {
        load_file(&entry.path, limits).map(|_| ())
    });
    let notice = match &choice {
        crate::skin::Choice::Skin { entry, notice } => {
            if let Ok(assets) = load_file(&entry.path, limits) {
                loaded.id = entry.id.clone();
                loaded.bar = assets.bar_size();
                loaded.assets = Some(Rc::new(assets));
            }
            notice
                .clone()
                .map(|notice| notice.to_string())
                .unwrap_or_default()
        }
        crate::skin::Choice::Builtin { notice } => notice
            .clone()
            .map(|notice| {
                eprintln!("{notice}");
                notice.to_string()
            })
            .unwrap_or_default(),
    };
    (loaded, notice)
}
/// Reads and parses one skin file.
fn load_file(path: &std::path::Path, limits: &Limits) -> Result<Assets, SkinError> {
    let bytes = std::fs::read(path).map_err(|error| SkinError::Io(error.to_string()))?;
    crate::skin::load_any(&bytes, limits)
}
/// The model the bar draws: geometry, backdrop, controls, and the mode box.
type Model = (u32, u32, Image, Vec<BarControl>, bool, ModeRect);
/// Builds the whole model at one scale.
///
///
/// This is where the composite order lives (`docs/SKIN_FORMAT.md` §6.4): the
/// backdrop first, then each control's opaque tile on top, with no colour key and
/// no mask. A skin that declares nothing for a control simply has no picture
/// there, and a mode button with no whole-tile picture is drawn as live text.
fn build_model(skin: &Rc<RefCell<LoadedSkin>>, limits: &Limits, scale: u32) -> Model {
    let mut loaded = skin.borrow_mut();
    let bar = loaded.bar;
    let (backdrop, controls, mode_text, mode_rect) = {
        let assets = loaded.assets.clone();
        let id = loaded.id.clone();
        let states = loaded.states.clone();
        let is_bangla = loaded.bangla;
        build_rows(
            &mut loaded,
            assets.as_ref(),
            &id,
            &states,
            is_bangla,
            scale,
            limits,
        )
    };
    (bar.0, bar.1, backdrop, controls, mode_text, mode_rect)
}
/// Pushes a model into the window: size, backdrop, rows and the mode box.
///
///
/// The window's size is a property binding on `bar-width`/`bar-height`, so it is
/// set here, before the rows: the first frame is then drawn at the skin's size
/// rather than at the default and resized afterwards.
fn apply_model(ui: &AvroTopBar, model_ref: &slint::VecModel<BarControl>, built: Model) {
    let (width, height, backdrop, rows, mode_text, mode_rect) = built;
    ui.set_bar_width(width as f32);
    ui.set_bar_height(height as f32);
    ui.set_backdrop(backdrop);
    ui.set_mode_shows_text(mode_text);
    ui.set_mode_x(mode_rect.0 as f32);
    ui.set_mode_y(mode_rect.1 as f32);
    ui.set_mode_width(mode_rect.2 as f32);
    ui.set_mode_height(mode_rect.3 as f32);
    model_ref.set_vec(rows);
}
/// Renders and assembles one row per control.
/// Where the mode button is drawn, in the skin's logical pixels.
type ModeRect = Box4;
/// A rectangle in the skin's logical pixels: left, top, width, height.
type Box4 = (u32, u32, u32, u32);
/// A control's draw rectangle and its hit rectangle.
#[allow(dead_code)]
type Pair = (Box4, Box4);
fn build_rows(
    loaded: &mut LoadedSkin,
    assets: Option<&Rc<Assets>>,
    id: &SkinId,
    states: &HashMap<String, State>,
    is_bangla: bool,
    scale: u32,
    _limits: &Limits,
) -> (Image, Vec<BarControl>, bool, ModeRect) {
    let label = if is_bangla {
        "বাংলা"
    } else {
        "English"
    };
    let backdrop = match assets {
        None => Image::default(),
        Some(assets) => picture(loaded, assets, id, "background", State::Normal, None, scale)
            .unwrap_or_default(),
    };
    let mut rows = Vec::new();
    let mut mode_text = true;
    let mut mode_rect = (0, 0, 0, 0);
    for control in CONTROL_IDS {
        let state = states.get(control).copied().unwrap_or(State::Normal);
        let label_for = if control == "keyboard-mode" {
            Some(label)
        } else {
            None
        };
        let image =
            assets.and_then(|assets| picture(loaded, assets, id, control, state, label_for, scale));
        let (draw, hit) = geometry(assets, control, loaded.bar);
        if control == "keyboard-mode" {
            // Text only when the skin has no whole-state tile for this label: a
            // plate rasterises to an image too, but it still needs its word.
            let reference = AssetRef::new(control, state, label_for);
            mode_text = match assets {
                Some(assets) => !assets.is_whole_tile(&reference),
                None => true,
            };
            mode_rect = (draw.0, draw.1, draw.2, draw.3);
        }
        rows.push(BarControl {
            id: SharedString::from(control),
            x: draw.0 as f32,
            y: draw.1 as f32,
            width: draw.2 as f32,
            height: draw.3 as f32,
            hit_x: hit.0 as f32,
            hit_y: hit.1 as f32,
            hit_width: hit.2 as f32,
            hit_height: hit.3 as f32,
            has_picture: image.is_some(),
            picture: image.unwrap_or_default(),
        });
    }
    (backdrop, rows, mode_text, mode_rect)
}
/// One control's draw and hit rectangles, from the skin.
///
///
/// The built-in geometry is the `.slint` file's default model; a loaded skin
/// always supplies both. `hit` differs from `draw` only where the skin says so
/// (the built-in emblem's 36 px gutter).
fn geometry(assets: Option<&Rc<Assets>>, id: &str, bar: (u32, u32)) -> Pair {
    match assets {
        None => builtin_geometry(id, bar),
        Some(assets) => match assets.buttons().iter().find(|button| button.id == id) {
            Some(button) => (
                (button.draw.x, button.draw.y, button.draw.w, button.draw.h),
                (button.hit.x, button.hit.y, button.hit.w, button.hit.h),
            ),
            None => ((0, 0, 0, 0), (0, 0, 0, 0)),
        },
    }
}
/// The built-in artwork's geometry: the original's numbers (`R-D46`).
fn builtin_geometry(id: &str, bar: (u32, u32)) -> Pair {
    let _ = bar;
    match id {
        "avro-icon" => ((3, 0, 30, 30), (0, 0, 36, 30)),
        "keyboard-mode" => ((35, 0, 55, 22), (35, 0, 55, 22)),
        "keyboard-layout" => ((35, 22, 55, 8), (35, 22, 55, 8)),
        "layout-viewer" => ((92, 0, 30, 30), (92, 0, 30, 30)),
        "avro-mouse" => ((124, 0, 30, 30), (124, 0, 30, 30)),
        "tools" => ((156, 0, 30, 30), (156, 0, 30, 30)),
        "web" => ((188, 0, 30, 30), (188, 0, 30, 30)),
        "help" => ((220, 0, 30, 30), (220, 0, 30, 30)),
        "exit" => ((252, 0, 30, 30), (252, 0, 30, 30)),
        _ => ((0, 0, 0, 0), (0, 0, 0, 0)),
    }
}
/// One picture, through the cache and out as a Slint image.
fn picture(
    loaded: &mut LoadedSkin,
    assets: &Assets,
    skin: &SkinId,
    id: &str,
    state: State,
    label: Option<&str>,
    scale: u32,
) -> Option<Image> {
    let asset = AssetRef::new(id, state, label);
    let key = CacheKey::new(skin, &asset, scale);
    if loaded.cache.get(&key).is_some() {
        let image = loaded.cache.get_or_render(key, || unreachable!()).ok()?;
        return Some(to_slint(image));
    }
    let rendered: RgbaImage = assets.image_at(&asset, scale).ok()?;
    loaded.renders += 1;
    let image = loaded
        .cache
        .get_or_render(key, || Ok(rendered))
        .ok()?
        .clone();
    Some(to_slint(&image))
}
/// A premultiplied raster as a Slint image, with no colour conversion.
fn to_slint(image: &RgbaImage) -> Image {
    let buffer = SharedPixelBuffer::clone_from_slice(&image.pixels, image.width, image.height);
    Image::from_rgba8_premultiplied(buffer)
}
/// One control's model row at a state, for the hover/press path.
fn control_row(
    skin: &Rc<RefCell<LoadedSkin>>,
    _limits: &Limits,
    id: &str,
    state: State,
    scale: u32,
) -> Option<BarControl> {
    let mut loaded = skin.borrow_mut();
    let assets = loaded.assets.clone()?;
    let skin_id = loaded.id.clone();
    let is_bangla = loaded.bangla;
    let label = if is_bangla {
        "বাংলা"
    } else {
        "English"
    };
    let label_for = if id == "keyboard-mode" {
        Some(label)
    } else {
        None
    };
    let image = picture(&mut loaded, &assets, &skin_id, id, state, label_for, scale)?;
    let (draw, hit) = geometry(Some(&assets), id, loaded.bar);
    Some(BarControl {
        id: SharedString::from(id),
        x: draw.0 as f32,
        y: draw.1 as f32,
        width: draw.2 as f32,
        height: draw.3 as f32,
        hit_x: hit.0 as f32,
        hit_y: hit.1 as f32,
        hit_width: hit.2 as f32,
        hit_height: hit.3 as f32,
        picture: image,
        has_picture: true,
    })
}
/// Replaces one row of the model, by id.
///
///
/// The model is a `VecModel` the controller owns, so changing one control's
/// picture does not rebuild the other eight: a hover repaints one control and
/// leaves the rest of the bar untouched.
fn set_row(model: &slint::VecModel<BarControl>, row: BarControl) {
    use slint::Model as _;
    let position = model.iter().position(|existing| existing.id == row.id);
    if let Some(position) = position {
        model.set_row_data(position, row);
    }
}
/// The menu labels the layout dropdown offers, in order.
#[must_use]
pub fn layout_labels() -> Vec<String> {
    LAYOUTS.iter().map(|entry| entry.label.to_owned()).collect()
}
/// The directory the original keeps its keyboard layouts in.
///
///
/// `AVRO_LAYOUT_DIR` is a harness seam, like `AVRO_SKIN_DIR`: it makes one
/// directory the whole layout world, so a test or a demo never depends on the
/// machine's install. Without it the original's own folder is used, because the
/// layout files are its data (`docs/REVERSE_ENGINEERING.md` §1).
#[must_use]
pub fn layout_dir() -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("AVRO_LAYOUT_DIR").filter(|value| !value.is_empty()) {
        return Some(std::path::PathBuf::from(dir));
    }
    std::env::var_os("PROGRAMDATA")
        .filter(|dir| !dir.is_empty())
        .map(std::path::PathBuf::from)
        .map(|dir| dir.join("Avro Keyboard").join("Keyboard Layouts"))
}
/// Every layout the menu offers: the built-in phonetic mode, then one row per
/// installed `.avrolayout` file.
///
///
/// The built-in mode is first because it is not a file and is always available;
/// it is also the one the bar starts on. The files follow in the directory's
/// own order, and a missing directory leaves just the built-in row — the menu
/// must never be empty, because that is where the user changes layout from.
#[must_use]
pub fn discover_layouts() -> Vec<String> {
    let mut layouts = vec![String::from(LAYOUTS[0].label)];
    let Some(dir) = layout_dir() else {
        return layouts;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return layouts;
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("avrolayout"))
        })
        .filter_map(|path| path.file_stem().map(std::ffi::OsStr::to_owned))
        .filter_map(|stem| stem.to_str().map(layout_label))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    layouts.extend(names);
    layouts
}
/// Splits the installed layouts into the menu's two submenus.
///
/// The built-in phonetic mode is not in `layouts` here — it gets its own row —
/// so this only groups the files, by the language their label names. The format
/// carries no language field, and the file names do: a name that mentions
/// Arabic or English is offered under "Other Layouts", everything else under
/// "Bangla Layouts". A machine whose layouts are all Bangla therefore gets no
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

/// The label a layout file's stem becomes in the menu.
///
///
/// The files use underscores where the original's menu shows a space
/// (`Munir_Optima__uni_` is "Munir Optima"), so the stem is normalised: each
/// underscore becomes a space and runs of them collapse. Parenthesised text is
/// kept, because it is how the original distinguishes two layouts that would
/// otherwise read the same.
#[must_use]
pub fn layout_label(stem: &str) -> String {
    let spaced = stem.replace('_', " ");
    let mut label = String::with_capacity(spaced.len());
    for word in spaced.split_whitespace() {
        if !label.is_empty() {
            label.push(' ');
        }
        label.push_str(word);
    }
    label
}
/// One control, as the window would place and draw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlReport {
    /// The button id.
    pub id: String,
    /// Where the picture is drawn: `x, y, width, height`.
    pub draw: Box4,
    /// Where a click is claimed.
    pub hit: Box4,
    /// The rasterised picture's size, when there is one.
    pub picture: Option<Box4>,
    /// Whether the control has a picture at all.
    pub has_picture: bool,
}
/// A skin's bar, measured exactly as the window draws it, with no window.
///
///
/// This exists for two callers that cannot open a window: `cargo test`, which
/// must run on a machine with no display, and the `avro-topbar --report` path,
/// which is how the bar's geometry is shown as evidence rather than asserted.
/// It is the *same* code the window uses — [`build_model`] — so a passing report
/// is a statement about the bar, not about a parallel implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarReport {
    /// The bar's logical size.
    pub bar: (u32, u32),
    /// The backdrop picture's size, when the skin ships one.
    pub backdrop: Option<Box4>,
    /// Every control, in the bar's order.
    pub controls: Vec<ControlReport>,
    /// Whether the mode label is drawn as text.
    pub mode_shows_text: bool,
    /// The mode button's box.
    pub mode_rect: Box4,
    /// The scale the pictures were rasterised at.
    pub scale: u32,
    /// Cache hits, misses and rasterisations.
    pub cache: (u64, u64, u32),
}
/// Measures a skin as the bar would draw it, at `scale`.
///
///
/// # Errors
///
///
/// Whatever the reader or the rasteriser refuses; a skin that fails here is a
/// skin the window would fall back to the built-in art for.
pub fn inspect(
    bytes: &[u8],
    limits: &Limits,
    scale: u32,
    bangla: bool,
) -> Result<BarReport, SkinError> {
    let assets = crate::skin::load_any(bytes, limits)?;
    let bar = assets.bar_size();
    let loaded = Rc::new(RefCell::new(LoadedSkin {
        assets: Some(Rc::new(assets)),
        id: SkinId::new("<inspect>"),
        bar,
        scale,
        states: HashMap::new(),
        cache: RenderCache::new(),
        renders: 0,
        bangla,
    }));
    let (width, height, backdrop, rows, mode_text, mode_rect) = build_model(&loaded, limits, scale);
    let skin = loaded.borrow();
    Ok(BarReport {
        bar: (width, height),
        backdrop: if backdrop.size().width == 0 {
            None
        } else {
            Some((0, 0, backdrop.size().width, backdrop.size().height))
        },
        controls: rows
            .iter()
            .map(|row| ControlReport {
                id: row.id.to_string(),
                draw: (
                    row.x as u32,
                    row.y as u32,
                    row.width as u32,
                    row.height as u32,
                ),
                hit: (
                    row.hit_x as u32,
                    row.hit_y as u32,
                    row.hit_width as u32,
                    row.hit_height as u32,
                ),
                picture: row
                    .has_picture
                    .then(|| (0, 0, row.picture.size().width, row.picture.size().height)),
                has_picture: row.has_picture,
            })
            .collect(),
        mode_shows_text: mode_text,
        mode_rect,
        scale,
        cache: (skin.cache.hits(), skin.cache.misses(), skin.renders),
    })
}
/// What the cache did while one control went normal → over → down → normal.
///
///
/// This is the sharpness evidence that a display would otherwise be needed for:/
/// hovering one button must rasterise exactly one new picture, pressing it one
/// more, and returning to rest must be a **hit** on the picture that was already
/// rendered. A bar that re-rasterised on every move would look identical and cost
/// a frame each time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interaction {
    /// The stage's name, in order.
    pub stage: &'static str,
    /// Cache hits, misses and rasterisations at that point.
    pub cache: (u64, u64, u32),
}
/// Runs one control through its states and reports the cache after each.
///
///
/// # Errors
///
///
/// Whatever the reader or the rasteriser refuses.
pub fn exercise(
    bytes: &[u8],
    limits: &Limits,
    scale: u32,
    id: &str,
) -> Result<Vec<Interaction>, SkinError> {
    let assets = crate::skin::load_any(bytes, limits)?;
    let bar = assets.bar_size();
    let skin_id = SkinId::new("<exercise>");
    let loaded = Rc::new(RefCell::new(LoadedSkin {
        assets: Some(Rc::new(assets)),
        id: skin_id.clone(),
        bar,
        scale,
        states: HashMap::new(),
        cache: RenderCache::new(),
        renders: 0,
        bangla: false,
    }));
    // The first build renders the rest state of every control, the backdrop and
    // the mode tile: that is the "as drawn at rest" baseline.
    build_model(&loaded, limits, scale);
    let mut stages = Vec::new();
    let counters = |loaded: &Rc<RefCell<LoadedSkin>>| {
        let skin = loaded.borrow();
        (skin.cache.hits(), skin.cache.misses(), skin.renders)
    };
    stages.push(Interaction {
        stage: "rest",
        cache: counters(&loaded),
    });
    for (name, state) in [
        ("over", State::Over),
        ("down", State::Down),
        ("rest-again", State::Normal),
    ] {
        {
            let mut skin = loaded.borrow_mut();
            skin.states.insert(String::from(id), state);
        }
        let scale_now = loaded.borrow().scale;
        let row = control_row(&loaded, limits, id, state, scale_now);
        if row.is_none() {
            return Err(SkinError::MissingAsset(String::from(id)));
        }
        stages.push(Interaction {
            stage: name,
            cache: counters(&loaded),
        });
    }
    Ok(stages)
}
/// A cheap fingerprint of a picture, so two runs can be compared as evidence.
///
///
/// Not a checksum for integrity: it is a number a person can compare between two
/// `--report` runs to see that the mode button really is a different picture
/// after a label change.
#[must_use]
pub fn fingerprint(image: &RgbaImage) -> u64 {
    crate::skin::fingerprint(image)
}
/// The built-in bar's geometry, as the window draws it with no skin.
///
///
/// The artwork itself is compiled into the `.slint` file; this is the half that
/// can be measured without a window, and it is the half a failing skin falls back
/// to. Printing it is the evidence for "a corrupt skin leaves the built-in bar
/// alone".
#[must_use]
pub fn builtin_report() -> BarReport {
    BarReport {
        bar: (285, 30),
        backdrop: Some((0, 0, 285, 30)),
        controls: CONTROL_IDS
            .iter()
            .map(|id| {
                let (draw, hit) = builtin_geometry(id, (285, 30));
                ControlReport {
                    id: String::from(*id),
                    draw,
                    hit,
                    picture: None,
                    has_picture: *id != "keyboard-mode",
                }
            })
            .collect(),
        mode_shows_text: true,
        mode_rect: (35, 0, 55, 22),
        scale: 1,
        cache: (0, 0, 0),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::{BUTTON_IDS, Rect};
    /// A 32×32 skin whose controls are laid out edge to edge, the shape of a    
    /// traced `Avro Flat` skin: every control is 32 wide and the bar is 288.
    const FLAT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:avro="urn:avro:skin"     width="288" height="64" viewBox="0 0 288 64">  <metadata>    <avro:skin format="svg" version="1">      <avro:bar width="288" height="32">        <avro:background rect="0,0,288,32"/>      </avro:bar>      <avro:button id="avro-icon" x="0" y="0" w="32" h="32" normal="0,0,32,32"/>      <avro:button id="keyboard-layout" x="64" y="0" w="32" h="32" normal="0,0,32,32"/>      <avro:button id="layout-viewer" x="96" y="0" w="32" h="32" normal="0,0,32,32"/>      <avro:button id="avro-mouse" x="128" y="0" w="32" h="32" normal="0,0,32,32"/>      <avro:button id="tools" x="160" y="0" w="32" h="32" normal="0,0,32,32"/>      <avro:button id="web" x="192" y="0" w="32" h="32" normal="0,0,32,32"/>      <avro:button id="help" x="224" y="0" w="32" h="32" normal="0,0,32,32"/>      <avro:button id="exit" x="256" y="0" w="32" h="32" normal="0,0,32,32"/>      <avro:mode id="keyboard-mode" x="32" y="0" w="32" h="32">        <avro:state state="normal" label="English" rect="0,32,32,32"/>        <avro:state state="normal" label="বাংলা" rect="32,32,32,32"/>      </avro:mode>    </avro:skin>  </metadata>  <rect x="0" y="0" width="32" height="32" fill="#224466"/>  <rect x="0" y="32" width="32" height="32" fill="#226644"/>  <rect x="32" y="32" width="32" height="32" fill="#aa0000"/></svg>"##;
    fn limits() -> Limits {
        Limits::default()
    }
    #[test]
    fn the_flat_skin_is_288_by_32_with_controls_at_every_32_pixels() {
        // The acceptance number for a traced `Avro Flat`: the bar is 288×32 and
        // the controls sit at 0/32/64/…/256, each 32 wide.
        let report = inspect(FLAT.as_bytes(), &limits(), 1, false).expect("the skin loads");
        assert_eq!(report.bar, (288, 32));
        assert!(!report.mode_shows_text, "the tile is a whole-state picture");
        for (index, control) in report.controls.iter().enumerate() {
            assert_eq!(control.id, BUTTON_IDS[index], "the bar's order");
            assert_eq!(
                control.draw,
                ((index as u32) * 32, 0, 32, 32),
                "{} is not at x={}",
                control.id,
                index * 32,
            );
            assert_eq!(control.hit, control.draw, "a traced skin has no gutter");
            assert_eq!(control.picture, Some((0, 0, 32, 32)));
        }
    }
    #[test]
    fn the_built_in_bar_keeps_the_original_geometry_and_its_gutter() {
        // The one place the built-in differs from a legacy skin: the emblem's hit
        // rect is the original's 36 px menu gutter, not its 30 px artwork.
        let report = builtin_report();
        assert_eq!(report.bar, (285, 30));
        let emblem = &report.controls[0];
        assert_eq!(emblem.id, "avro-icon");
        assert_eq!(emblem.draw, (3, 0, 30, 30));
        assert_eq!(emblem.hit, (0, 0, 36, 30));
        assert!(report.mode_shows_text, "the built-in mode is a word");
        assert_eq!(report.mode_rect, (35, 0, 55, 22));
    }
    #[test]
    fn hovering_then_pressing_renders_each_state_once_and_no_more() {
        // The cache evidence, headless: rest renders the whole bar, hovering one
        // control rasterises one more picture, pressing it one more, and going
        // back to rest is a hit rather than a third render.
        let stages = exercise(FLAT.as_bytes(), &limits(), 1, "tools").expect("the skin loads");
        let names: Vec<&str> = stages.iter().map(|stage| stage.stage).collect();
        assert_eq!(names, ["rest", "over", "down", "rest-again"]);
        let rest = stages[0].cache;
        assert_eq!(
            rest.1,
            u64::from(rest.2),
            "every miss at rest is one render"
        );
        assert_eq!(stages[1].cache.2, rest.2 + 1, "hover renders exactly one");
        assert_eq!(stages[2].cache.2, rest.2 + 2, "press renders exactly one");
        assert_eq!(
            stages[3].cache.2, stages[2].cache.2,
            "going back to rest must not re-render the normal picture",
        );
        assert_eq!(stages[3].cache.0, 1, "it is a hit");
    }
    #[test]
    fn a_scale_change_rasterises_again_at_the_new_scale() {
        let one = inspect(FLAT.as_bytes(), &limits(), 1, false).expect("loads");
        let two = inspect(FLAT.as_bytes(), &limits(), 2, false).expect("loads");
        assert_eq!(one.bar, two.bar, "the bar's logical size does not change");
        for (index, (small, large)) in one.controls.iter().zip(&two.controls).enumerate() {
            let (width, height) = match small.picture {
                Some((_, _, width, height)) => (width, height),
                None => continue,
            };
            assert_eq!(
                large.picture,
                Some((0, 0, width * 2, height * 2)),
                "{} is not 2x at scale 2",
                small.id,
            );
            // The element's logical size is still the skin's size: Slint must
            // never resize the image, because a 2x bitmap in a 2x box is exact
            // and a 1x bitmap in a 2x box is soft.
            assert_eq!(large.draw.2, one.controls[index].draw.2);
        }
        assert_eq!(two.scale, 2);
    }
    #[test]
    fn the_mode_picture_depends_on_the_label() {
        let english = inspect(FLAT.as_bytes(), &limits(), 1, false).expect("loads");
        let bangla = inspect(FLAT.as_bytes(), &limits(), 1, true).expect("loads");
        assert!(!english.mode_shows_text && !bangla.mode_shows_text);
        let assets = crate::skin::load_any(FLAT.as_bytes(), &limits()).expect("loads");
        let english_picture = assets
            .image(&AssetRef::new(
                "keyboard-mode",
                State::Normal,
                Some("English"),
            ))
            .expect("English renders");
        let bangla_picture = assets
            .image(&AssetRef::new("keyboard-mode", State::Normal, Some("বাংলা")))
            .expect("বাংলা renders");
        assert_ne!(
            fingerprint(&english_picture),
            fingerprint(&bangla_picture),
            "two labels are two cache keys and two pictures",
        );
    }
    #[test]
    fn a_skin_without_a_mode_tile_draws_live_text() {
        // A hand-authored skin that declares no `<avro:state>` must fall back to
        // the plate and the text, and the report must say so.
        let source = FLAT.replace(            r##"        <avro:state state="normal" label="English" rect="0,32,32,32"/>        <avro:state state="normal" label="বাংলা" rect="32,32,32,32"/>"##,            r##"        <avro:plate state="normal" rect="0,0,32,32"/>"##,        );
        let report = inspect(source.as_bytes(), &limits(), 1, false).expect("loads");
        assert!(report.mode_shows_text, "no tile, so the label is drawn");
        let mode = report
            .controls
            .iter()
            .find(|control| control.id == "keyboard-mode")
            .expect("the mode is a control");
        assert_eq!(mode.draw, (32, 0, 32, 32), "the text occupies the box");
    }
    #[test]
    fn the_reported_rect_matches_the_skin_for_every_control() {
        let report = inspect(FLAT.as_bytes(), &limits(), 1, false).expect("loads");
        let assets = crate::skin::load_any(FLAT.as_bytes(), &limits()).expect("loads");
        for control in &report.controls {
            let declared = assets
                .buttons()
                .iter()
                .find(|button| button.id == control.id)
                .expect("every control is declared");
            assert_eq!(
                control.draw,
                (
                    declared.draw.x,
                    declared.draw.y,
                    declared.draw.w,
                    declared.draw.h
                ),
                "{}",
                control.id,
            );
            assert_eq!(
                control.hit,
                (
                    declared.hit.x,
                    declared.hit.y,
                    declared.hit.w,
                    declared.hit.h
                ),
                "{}",
                control.id,
            );
            let _ = Rect::new(0, 0, 1, 1);
        }
    }
    #[test]
    fn the_picker_lists_every_skin_with_its_id_and_badge() {
        use crate::skin::{SkinEntry, SkinFormat};
        let entries = vec![
            SkinEntry {
                id: SkinId::new("Avro Vista"),
                path: std::path::PathBuf::from("Avro Vista.avroskin"),
                format: SkinFormat::LegacyV5,
                name: Some(String::from("Avro Vista")),
            },
            SkinEntry {
                id: SkinId::new("Avro Vista 2"),
                path: std::path::PathBuf::from("Avro Vista 2.avroskin"),
                format: SkinFormat::LegacyV5,
                name: Some(String::from("Avro Vista")),
            },
            SkinEntry {
                id: SkinId::new("Default"),
                path: std::path::PathBuf::from("Default.avroskin"),
                format: SkinFormat::Vector,
                name: None,
            },
        ];
        let rows = picker_entries(&entries, Some("Avro Vista 2"));
        assert_eq!(rows.len(), 3);
        // Two skins, one display name: without the id the rows would be
        // indistinguishable, and the check mark would land on both.
        assert_eq!(rows[0].name, "Avro Vista");
        assert_eq!(rows[1].name, "Avro Vista");
        assert_ne!(rows[0].id, rows[1].id);
        assert!(!rows[0].selected);
        assert!(rows[1].selected, "the chosen id is checked, not the name");
        assert_eq!(rows[2].name, "Default", "no name falls back to the id");
        assert_eq!(rows[2].format, "SVG");
        assert_eq!(rows[0].format, "Classic");
    }
    #[test]
    fn the_thumbnail_is_the_bars_own_picture() {
        // The picker must not produce its own resample: the preview is the same
        // `Assets::image_at` the bar uses, so the two cannot disagree.
        let limits = limits();
        let preview = preview_picture(FLAT.as_bytes(), &limits, 1).expect("the skin has a preview");
        let assets = crate::skin::load_any(FLAT.as_bytes(), &limits).expect("loads");
        let expected = assets
            .preview()
            .and_then(|_| {
                assets
                    .image_at(&AssetRef::new("preview", State::Normal, None), 1)
                    .ok()
            })
            .or_else(|| {
                assets
                    .image_at(&AssetRef::new("background", State::Normal, None), 1)
                    .ok()
            })
            .expect("a preview or a backdrop");
        assert_eq!(fingerprint(&preview), fingerprint(&expected));
    }
    #[test]
    fn a_skin_without_a_preview_falls_back_to_its_backdrop() {
        let limits = limits();
        let source = FLAT;
        // The fixture has no `<avro:preview>` at all, so the thumbnail is the
        // backdrop — the same picture the bar paints first.
        let thumbnail = preview_picture(source.as_bytes(), &limits, 1).expect("the backdrop");
        let assets = crate::skin::load_any(source.as_bytes(), &limits).expect("loads");
        let backdrop = assets
            .image_at(&AssetRef::new("background", State::Normal, None), 1)
            .expect("a backdrop");
        assert_eq!(fingerprint(&thumbnail), fingerprint(&backdrop));
    }
    #[test]
    fn a_summary_counts_every_picture_including_the_preview() {
        let summary = summary(FLAT.as_bytes(), &limits()).expect("loads");
        assert_eq!(summary.bar, (288, 32));
        assert_eq!(summary.format, "SVG");
        // 8 buttons + 6 mode tiles + 2 plates? The fixture declares 8 buttons'
        // states, 2 mode tiles and a backdrop.
        assert!(summary.pictures >= 11, "{} pictures", summary.pictures);
        assert_eq!(summary.preview, None, "this fixture declares no preview");
    }
    #[test]
    fn selecting_a_corrupt_skin_keeps_the_one_on_screen() {
        // The rule `set_skin` follows, expressed without a window: a failure is a
        // sentence, not a change of what is drawn.
        let limits = limits();
        let previous = crate::skin::load_any(FLAT.as_bytes(), &limits).expect("the first skin");
        let bar_before = previous.bar_size();
        let error = crate::skin::load_any(b"not a skin", &limits).expect_err("refused");
        assert!(error.to_string().contains("not an Avro skin"), "{error}",);
        // Nothing about the skin that is already loaded changed.
        assert_eq!(previous.bar_size(), bar_before);
    }
    #[test]
    fn the_preview_picture_is_rendered_at_the_asked_scale() {
        let limits = limits();
        let one = preview_picture(FLAT.as_bytes(), &limits, 1).expect("1x");
        let two = preview_picture(FLAT.as_bytes(), &limits, 2).expect("2x");
        assert_eq!((two.width, two.height), (one.width * 2, one.height * 2));
    }
    /// Writes a skin whose bar is `width`x`height` into `dir`, and returns its entry.
    fn write_skin(
        dir: &std::path::Path,
        id: &str,
        width: u32,
        height: u32,
    ) -> crate::skin::SkinEntry {
        let source = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:avro="urn:avro:skin"     width="{width}" height="{height}" viewBox="0 0 {width} {height}">  <metadata>    <avro:skin format="svg" version="1">      <avro:name>{id}</avro:name>      <avro:bar width="{width}" height="{height}">        <avro:background rect="0,0,{width},{height}"/>      </avro:bar>      <avro:button id="avro-icon" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>      <avro:button id="keyboard-layout" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>      <avro:button id="layout-viewer" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>      <avro:button id="avro-mouse" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>      <avro:button id="tools" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>      <avro:button id="web" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>      <avro:button id="help" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>      <avro:button id="exit" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>      <avro:mode id="keyboard-mode" x="0" y="0" w="8" h="8">        <avro:state state="normal" label="English" rect="0,0,8,8"/>      </avro:mode>      <avro:preview rect="0,0,{width},{height}"/>    </avro:skin>  </metadata>  <rect x="0" y="0" width="8" height="8" fill="#224466"/></svg>"##,
        );
        let path = dir.join(format!("{id}.avroskin"));
        std::fs::write(&path, source).expect("the fixture is written");
        crate::skin::SkinEntry {
            id: SkinId::new(id),
            path,
            format: crate::skin::SkinFormat::Vector,
            name: None,
        }
    }
    fn picker_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("avro-picker-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the folder is made");
        dir
    }
    #[test]
    fn the_picker_model_has_a_row_with_a_preview_for_every_skin() {
        // The defect this pins: the first open used to show an empty window
        // because the rows were assembled before the window existed.
        let dir = picker_dir("twelve");
        let entries: Vec<_> = (0..12)
            .map(|index| write_skin(&dir, &format!("Skin {index}"), 285, 30))
            .collect();
        let mut cache = PreviewCache::new();
        let model = PickerModel::build(&entries, Some("Skin 3"), 1, &limits(), "", &mut cache);
        assert_eq!(model.rows.len(), 12, "one row per skin, on the first build");
        assert_eq!(cache.renders(), 12, "every preview rendered once");
        for row in &model.rows {
            assert!(!row.preview.pixels.is_empty(), "{}", row.id);
            assert_eq!((row.preview.width, row.preview.height), (285, 30));
            assert!(!row.name.is_empty());
            assert_eq!(row.format, "SVG");
            assert_eq!(row.selected, row.id == "Skin 3");
        }
        // Twelve rows fit without scrolling, and the height is their sum.
        assert_eq!(model.list_height, 12 * model.row_height);
        assert_eq!(model.width, 285 + PICKER_PADDING);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn the_picker_is_as_wide_as_its_widest_preview() {
        // `Avro Vista` is 339 wide: a 310-pixel window would clip it, and
        // shrinking it would be the resampling the project forbids.
        let dir = picker_dir("wide");
        let entries = vec![
            write_skin(&dir, "Narrow", 248, 28),
            write_skin(&dir, "Avro Vista", 339, 29),
            write_skin(&dir, "Avro Vista 2", 326, 30),
        ];
        let mut cache = PreviewCache::new();
        let model = PickerModel::build(&entries, None, 1, &limits(), "", &mut cache);
        assert_eq!(model.width, 339 + PICKER_PADDING, "at least 339 + 12");
        assert!(model.width >= 339 + 12);
        // At 2x the previews double, so the window doubles with them.
        let model2 = PickerModel::build(&entries, None, 2, &limits(), "", &mut cache);
        assert_eq!(model2.width, 339 * 2 + PICKER_PADDING);
        assert_eq!(model2.rows[1].preview.width, 678);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_second_build_is_served_from_the_preview_cache() {
        let dir = picker_dir("cache");
        let entries: Vec<_> = (0..12)
            .map(|index| write_skin(&dir, &format!("Cached {index}"), 285, 30))
            .collect();
        let mut cache = PreviewCache::new();
        let _first = PickerModel::build(&entries, None, 1, &limits(), "", &mut cache);
        assert_eq!(cache.renders(), 12);
        let _second = PickerModel::build(&entries, None, 1, &limits(), "", &mut cache);
        assert_eq!(cache.renders(), 12, "the second open renders nothing");
        // A change on disk invalidates it: the signature carries id, length and
        // modification time.
        std::fs::write(&entries[0].path, b"changed").expect("the file changes");
        let _changed = PickerModel::build(&entries, None, 1, &limits(), "", &mut cache);
        assert!(
            cache.renders() > 12,
            "a changed file must not be previewed from a stale picture",
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_notice_row_is_part_of_the_window_height() {
        let dir = picker_dir("notice");
        let entries = vec![write_skin(&dir, "One", 285, 30)];
        let mut cache = PreviewCache::new();
        let plain = PickerModel::build(&entries, None, 1, &limits(), "", &mut cache);
        let with = PickerModel::build(&entries, None, 1, &limits(), "Skin failed", &mut cache);
        assert!(!plain.has_notice);
        assert!(with.has_notice);
        assert_eq!(with.height(), plain.height() + NOTICE_ROW);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn the_slint_defaults_are_the_built_in_bar_and_match_the_report() {
        // The built-in bar has two halves: the geometry the report describes, and
        // the artwork in the `.slint` file's default `controls` model. The
        // controller must never overwrite the second with an empty model — that
        // is the defect that left a bar with a word and no buttons — so this
        // reads the `.slint` file and checks the two halves agree.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/topbar.slint");
        let text = std::fs::read_to_string(&path).expect("the .slint file is readable");
        let start = text
            .find("in property <[BarControl]> controls: [")
            .expect("the default controls model");
        let end = text[start..].find("];").expect("the model's end") + start;
        let model = &text[start..end];
        assert_eq!(
            model.matches("id: \"").count(),
            9,
            "nine controls in the built-in model",
        );
        // Exactly one control is a word rather than a picture: the mode button.
        assert_eq!(model.matches("has-picture: false").count(), 1);
        let mode = model
            .split("{ id: ")
            .find(|entry| entry.starts_with("\"keyboard-mode\""))
            .expect("the mode button is declared");
        assert!(mode.contains("has-picture: false"));
        // Every other row draws a compiled-in picture.
        assert_eq!(model.matches("has-picture: true").count(), 8);
        // The report the binary prints describes the same nine.
        assert_eq!(builtin_report().controls.len(), 9);
        assert!(!builtin_report().controls[1].has_picture);
    }
    #[test]
    fn a_loaded_skin_replaces_the_model_and_no_skin_leaves_it_alone() {
        // The rule `install_skin` follows, expressed without a window.
        let dir = picker_dir("replace");
        let entry = write_skin(&dir, "Replacement", 288, 32);
        let bytes = std::fs::read(&entry.path).expect("the fixture is readable");
        let assets = crate::skin::load_any(&bytes, &limits()).expect("loads");
        let loaded = Rc::new(RefCell::new(LoadedSkin {
            assets: Some(Rc::new(assets)),
            id: SkinId::new("Replacement"),
            bar: (288, 32),
            scale: 1,
            states: HashMap::new(),
            cache: RenderCache::new(),
            renders: 0,
            bangla: false,
        }));
        let (width, height, _, rows, _, _) = build_model(&loaded, &limits(), 1);
        assert_eq!((width, height), (288, 32));
        assert_eq!(rows.len(), 9);
        // A skin supplies its own pictures, so every row draws one.
        assert!(rows.iter().all(|row| row.has_picture));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_layout_file_stem_becomes_the_menu_label() {
        // The original's file names use underscores where the menu shows spaces,
        // and one carries a parenthesis it must keep.
        assert_eq!(layout_label("Munir_Optima__uni_"), "Munir Optima uni");
        assert_eq!(
            layout_label("Kyo Arabic Easy (Arabic Phonetic)"),
            "Kyo Arabic Easy (Arabic Phonetic)"
        );
        assert_eq!(layout_label("Bijoy Layout"), "Bijoy Layout");
    }
    #[test]
    fn the_layout_menu_is_the_installed_files_after_the_built_in_mode() {
        // A directory of fixtures, so the answer does not depend on what is
        // installed on the machine running the test.
        let dir = std::env::temp_dir().join(format!("avro-layouts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["Bijoy Layout.avrolayout", "Probhat.avrolayout", "notes.txt"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        // SAFETY: this test owns the variable for its own duration; the crate
        // reads it only here and in the demo binary.
        unsafe { std::env::set_var("AVRO_LAYOUT_DIR", &dir) };
        let layouts = discover_layouts();
        unsafe { std::env::remove_var("AVRO_LAYOUT_DIR") };
        assert_eq!(
            layouts.first().map(String::as_str),
            Some(LAYOUTS[0].label),
            "the built-in phonetic mode comes first",
        );
        // Sorted, and the file that is not a layout is not offered.
        assert_eq!(
            layouts[1..],
            [String::from("Bijoy Layout"), String::from("Probhat")],
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_missing_layout_directory_still_offers_the_built_in_mode() {
        // The menu is where layout is changed, so it must never be empty.
        let dir = std::env::temp_dir().join(format!("avro-no-layouts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // SAFETY: as above; the path does not exist, which is the point.
        unsafe { std::env::set_var("AVRO_LAYOUT_DIR", &dir) };
        let layouts = discover_layouts();
        unsafe { std::env::remove_var("AVRO_LAYOUT_DIR") };
        assert_eq!(layouts.len(), 1);
        assert_eq!(layouts[0], LAYOUTS[0].label);
    }
    #[test]
    fn every_control_has_a_hint_and_the_mode_hint_follows_the_mode() {
        // A control with no hint is a blank tooltip, which reads as a bug.
        for id in CONTROL_IDS {
            assert!(!hint_for(id, false).is_empty(), "{id} has no hint");
        }
        // The mode button says what a click will do, so its text depends on the
        // mode rather than on the button.
        assert_ne!(
            hint_for("keyboard-mode", true),
            hint_for("keyboard-mode", false)
        );
        assert!(hint_for("keyboard-mode", false).contains("Bangla"));
        assert!(hint_for("keyboard-mode", true).contains("English"));
        // The emblem's hint is the original's two sentences, verbatim.
        assert_eq!(
            hint_for("avro-icon", false),
            "Drag to move TopBar. Click for menu."
        );
    }

    #[test]
    fn layouts_split_into_the_two_language_groups() {
        let files: Vec<String> = [
            "Avro Easy",
            "Bornona",
            "Kyo Arabic Easy (Arabic Phonetic)",
            "Probhat",
            "A Layout Named English",
        ]
        .iter()
        .map(|name| String::from(*name))
        .collect();
        let (bangla, other) = group_layouts(&files);
        assert_eq!(
            bangla,
            [
                String::from("Avro Easy"),
                String::from("Bornona"),
                String::from("Probhat")
            ],
        );
        assert_eq!(
            other,
            [
                String::from("Kyo Arabic Easy (Arabic Phonetic)"),
                String::from("A Layout Named English"),
            ],
        );
    }

    #[test]
    fn a_group_with_nothing_in_it_is_not_offered() {
        // A machine with only Bangla layouts must not get an empty submenu.
        let (bangla, other) = group_layouts(&[String::from("Bornona")]);
        assert_eq!(bangla.len(), 1);
        assert!(other.is_empty());
        let (bangla, other) = group_layouts(&[]);
        assert!(bangla.is_empty() && other.is_empty());
    }

    #[test]
    fn every_layout_lands_in_exactly_one_group() {
        // A layout silently dropped by the split is a layout the user cannot
        // select, so the two groups must account for every row.
        let files: Vec<String> = (0..12).map(|n| format!("Layout {n}")).collect();
        let (bangla, other) = group_layouts(&files);
        assert_eq!(bangla.len() + other.len(), files.len());
    }
}
/// One row of the skin picker, as a value.
///
///
/// The picker window takes Slint structs, but the *decision* about what a row
/// says is here: it is testable without a window, and it is the same data whether
/// it is drawn or printed by `--report-skins`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerEntry {
    /// The file stem, which is what a choice is stored as and what is clicked.
    pub id: String,
    /// The display name from inside the file (falls back to the id).
    pub name: String,
    /// `SVG` or `Classic`.
    pub format: String,
    /// Whether this is the skin the bar is drawing.
    pub selected: bool,
}
/// The rows a picker shows for a scan, with the current skin checked.
///
///
/// The display name is not unique — `Avro Vista` and `Avro Vista 2` both call
/// themselves `Avro Vista` — so the row carries the **id** as well: without it
/// the two rows would be indistinguishable, and the choice is stored as the id.
#[must_use]
pub fn picker_entries(entries: &[SkinEntry], selected: Option<&str>) -> Vec<PickerEntry> {
    entries
        .iter()
        .map(|entry| PickerEntry {
            id: entry.id.to_string(),
            name: String::from(entry.display_name()),
            format: match entry.format {
                SkinFormat::Vector => String::from("SVG"),
                SkinFormat::LegacyV5 => String::from("Classic"),
            },
            selected: selected == Some(entry.id.as_str()),
        })
        .collect()
}
/// The picker's preview for a skin: its `<avro:preview>`, else its backdrop.
///
///
/// Rendered through the same `Assets::image_at` the bar uses, at the same integer
/// scale, so a fingerprint comparison can prove the thumbnail and the bar agree —
/// a preview produced by its own resample would be a second implementation that
/// could drift.
#[must_use]
pub fn preview_picture(bytes: &[u8], limits: &Limits, scale: u32) -> Option<RgbaImage> {
    let assets = crate::skin::load_any(bytes, limits).ok()?;
    assets
        .preview()
        .and_then(|_| {
            assets
                .image_at(&AssetRef::new("preview", State::Normal, None), scale)
                .ok()
        })
        .or_else(|| {
            assets
                .image_at(&AssetRef::new("background", State::Normal, None), scale)
                .ok()
        })
}
/// What one skin file is, for `--report-skins`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinSummary {
    /// The bar's logical size.
    pub bar: (u32, u32),
    /// How many pictures the skin holds: 32 for a traced legacy skin.
    pub pictures: usize,
    /// The preview's size at 1×, when the skin ships one.
    pub preview: Option<(u32, u32)>,
    /// The display name from inside the file.
    pub name: Option<String>,
    /// `SVG` or `Classic`.
    pub format: String,
}
/// Summarises a skin file without opening a window.
///
///
/// # Errors
///
///
/// Whatever the reader refuses, with the file's own sentence.
pub fn summary(bytes: &[u8], limits: &Limits) -> Result<SkinSummary, SkinError> {
    let assets = crate::skin::load_any(bytes, limits)?;
    let preview = assets.preview().map(|image| (image.width, image.height));
    let pictures = match &assets {
        Assets::Vector(skin) => skin.assets().count(),
        Assets::Legacy(skin) => skin.images().count(),
    };
    Ok(SkinSummary {
        bar: assets.bar_size(),
        pictures,
        preview,
        name: match &assets {
            Assets::Vector(skin) => skin.name().map(str::to_owned),
            Assets::Legacy(skin) => skin.name.clone(),
        },
        format: match assets.format() {
            SkinFormat::Vector => String::from("SVG"),
            SkinFormat::LegacyV5 => String::from("Classic"),
        },
    })
}
/// The settings file this session uses.
///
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
/// The skin file the stored choice resolves to, if any.
///
///
/// This is the headless half of startup: the same scan, the same resolver and the
/// same preference the window uses, returning a path instead of a window. A
/// choice that cannot be loaded resolves to `None`, which is the built-in bar.
#[must_use]
pub fn stored_skin(
    settings: &TopBarSettings,
    limits: &Limits,
) -> (Option<std::path::PathBuf>, String) {
    let Some(chosen) = settings.skin.as_deref() else {
        // Nothing chosen is not a failure: the built-in bar, and nothing to say.
        return (None, String::new());
    };
    let entries = discover().entries;
    let choice = resolve(&entries, Some(chosen), settings.preference, |entry| {
        load_file(&entry.path, limits).map(|_| ())
    });
    match choice {
        crate::skin::Choice::Skin { entry, notice } => (
            Some(entry.path.clone()),
            notice.map(|notice| notice.to_string()).unwrap_or_default(),
        ),
        crate::skin::Choice::Builtin { notice } => (
            None,
            notice
                .map(|notice| notice.to_string())
                .unwrap_or_else(|| format!("Skin failed to load: {chosen}: no such skin")),
        ),
    }
}
/// A picker row with its preview already rasterised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerRow {
    /// The file stem: what a click applies and what settings store.
    pub id: String,
    /// The display name from inside the file.
    pub name: String,
    /// `SVG` or `Classic`.
    pub format: String,
    /// Whether this is the skin the bar is drawing.
    pub selected: bool,
    /// The preview at the picker's scale — the same `Assets::image_at` the bar    
    /// uses, so the thumbnail cannot disagree with the bar.
    pub preview: RgbaImage,
}
/// Everything the picker window is told: rows, size and list height.
///
///
/// Built by [`PickerModel::build`], which is pure apart from the preview cache,
/// so `cargo test` can assert what the window will show without a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerModel {
    /// One row per skin, in the scan's order.
    pub rows: Vec<PickerRow>,
    /// The window's width: the widest preview plus the window's padding.    
    ///    
    /// Never a downscale: `Avro Vista` is 339 wide, so the picker is at least    
    /// 351, and a narrower window would clip its preview rather than shrink it.
    pub width: u32,
    /// The tallest preview's height plus one text line.
    pub row_height: u32,
    /// The list's height: `min(rows, 12)` rows.
    pub list_height: u32,
    /// Whether a notice row is showing, which the window adds to its height.
    pub has_notice: bool,
}
impl PickerModel {
    /// Builds the model for a scan, at a scale.    
    ///    
    /// # Errors    
    ///    
    /// None: a skin whose preview cannot be rendered still gets a row, with a    
    /// transparent placeholder, because a missing thumbnail must not hide an    
    /// otherwise selectable skin.
    #[must_use]
    pub fn build(
        entries: &[SkinEntry],
        selected: Option<&str>,
        scale: u32,
        limits: &Limits,
        notice: &str,
        cache: &mut PreviewCache,
    ) -> Self {
        cache.sync(entries);
        let rows: Vec<PickerRow> = entries
            .iter()
            .map(|entry| {
                let preview = cache
                    .get_or_render(entry, scale, limits)
                    .cloned()
                    .unwrap_or_else(placeholder);
                PickerRow {
                    id: entry.id.to_string(),
                    name: String::from(entry.display_name()),
                    format: match entry.format {
                        SkinFormat::Vector => String::from("SVG"),
                        SkinFormat::LegacyV5 => String::from("Classic"),
                    },
                    selected: selected == Some(entry.id.as_str()),
                    preview,
                }
            })
            .collect();
        let widest = rows.iter().map(|row| row.preview.width).max().unwrap_or(1);
        let tallest = rows.iter().map(|row| row.preview.height).max().unwrap_or(1);
        let row_height = tallest + TEXT_LINE;
        let visible = rows.len().clamp(1, MAX_VISIBLE_ROWS) as u32;
        Self {
            rows,
            // Six pixels of padding plus a scroll bar's width: the preview is
            // never clipped and never rescaled.
            width: widest + PICKER_PADDING,
            row_height,
            list_height: visible * row_height,
            has_notice: !notice.is_empty(),
        }
    }
    /// The height the window needs.    
    ///    
    /// The preview box and the text line are part of each row, so the window is    
    /// the list plus the padding, plus the notice when there is one.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.list_height + PICKER_PADDING + if self.has_notice { NOTICE_ROW } else { 0 }
    }
    /// The model as the window's own structs.
    #[must_use]
    pub fn rows_slint(&self) -> Vec<SkinRow> {
        self.rows
            .iter()
            .map(|row| SkinRow {
                id: SharedString::from(row.id.as_str()),
                name: SharedString::from(row.name.as_str()),
                format: SharedString::from(row.format.as_str()),
                selected: row.selected,
                preview: to_slint(&row.preview),
                preview_width: row.preview.width as f32,
                preview_height: row.preview.height as f32,
            })
            .collect()
    }
}
/// The text line under a row's preview, in logical pixels.
const TEXT_LINE: u32 = 18;
/// The window's padding: six pixels on each side, so the widest preview never
const PICKER_PADDING: u32 = 12;
/// The notice row's height, matching [`SkinRow`]'s text line.
const NOTICE_ROW: u32 = 22;
/// Twelve rows fit before the list scrolls.
const MAX_VISIBLE_ROWS: usize = 12;
/// A transparent one-pixel picture, for a skin whose preview will not render.
fn placeholder() -> RgbaImage {
    RgbaImage {
        width: 1,
        height: 1,
        pixels: vec![0, 0, 0, 0],
    }
}
/// Rendered previews, keyed by skin id and scale.
///
///
/// Twelve previews at 1× cost a second of release time (`--report-skins` does
/// exactly this work), so the first open pays it once and every later open is a
/// lookup. The cache is thrown away when the scan changes, which the signature —
/// id, length and modification time — decides: a skin edited on disk must not be
/// previewed from a stale picture.
#[derive(Debug, Default)]
pub struct PreviewCache {
    images: HashMap<(String, u32), RgbaImage>,
    signature: Vec<(String, u64, u64)>,
    renders: u32,
}
impl PreviewCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    /// How many previews have been rasterised.
    #[must_use]
    pub fn renders(&self) -> u32 {
        self.renders
    }
    /// Drops everything if the scan's id/length/mtime signature changed.
    pub fn sync(&mut self, entries: &[SkinEntry]) {
        let signature: Vec<(String, u64, u64)> = entries
            .iter()
            .map(|entry| {
                let metadata = std::fs::metadata(&entry.path).ok();
                let length = metadata.as_ref().map_or(0, std::fs::Metadata::len);
                let modified = metadata
                    .and_then(|metadata| metadata.modified().ok())
                    .and_then(|time| {
                        time.duration_since(std::time::UNIX_EPOCH)
                            .ok()
                            .map(|since| since.as_secs())
                    })
                    .unwrap_or(0);
                (entry.id.to_string(), length, modified)
            })
            .collect();
        if signature != self.signature {
            self.images.clear();
            self.signature = signature;
        }
    }
    /// The preview for an entry at `scale`, rendering it on a miss.
    pub fn get_or_render(
        &mut self,
        entry: &SkinEntry,
        scale: u32,
        limits: &Limits,
    ) -> Option<&RgbaImage> {
        let key = (entry.id.to_string(), scale);
        if !self.images.contains_key(&key) {
            let bytes = std::fs::read(&entry.path).ok()?;
            let image = preview_picture(&bytes, limits, scale)?;
            self.renders += 1;
            self.images.insert(key.clone(), image);
        }
        self.images.get(&key)
    }
}
