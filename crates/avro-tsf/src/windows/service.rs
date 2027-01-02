//! The text service, its key sink and the edit session that writes ranges.

use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::sync::atomic::{
    AtomicBool, AtomicIsize, AtomicU64, AtomicUsize, Ordering as AtomicOrdering,
};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use avro_core::dispatch::{self, KeyboardMode};
use avro_core::layout::{Layout, LayoutId};
use avro_core::{Phase, Session, SuggestionOptions};
use avro_ipc::{
    IpcMessage, KeyboardLayout, OutputMode as IpcOutputMode, PipeClient, PipeWriter,
    WindowsProfileKind, apply_activated_profile, resolve_target_profile,
};
use windows::Win32::Foundation::{E_FAIL, FALSE, HWND, LPARAM, TRUE, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetKeyboardState, INPUT, INPUT_0,
    INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
    ToUnicodeEx, VIRTUAL_KEY, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LWIN,
    VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RWIN, VK_SHIFT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, GUID_COMPARTMENT_KEYBOARD_DISABLED,
    GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION, GUID_COMPARTMENT_KEYBOARD_OPENCLOSE,
    GUID_PROP_ATTRIBUTE, GUID_PROP_LANGID, GUID_TFCAT_TIP_KEYBOARD, IEnumTfDisplayAttributeInfo,
    ITfCompartmentMgr, ITfComposition, ITfCompositionSink, ITfCompositionSink_Impl, ITfContext,
    ITfContextComposition, ITfDisplayAttributeInfo, ITfDisplayAttributeProvider,
    ITfDisplayAttributeProvider_Impl, ITfDocumentMgr, ITfEditRecord, ITfEditSession,
    ITfEditSession_Impl, ITfInputProcessorProfileActivationSink,
    ITfInputProcessorProfileActivationSink_Impl, ITfInputProcessorProfileMgr, ITfInsertAtSelection,
    ITfKeyEventSink, ITfKeyEventSink_Impl, ITfKeystrokeMgr, ITfProperty, ITfRange, ITfSource,
    ITfTextEditSink, ITfTextEditSink_Impl, ITfTextInputProcessor, ITfTextInputProcessor_Impl,
    ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl, ITfThreadFocusSink,
    ITfThreadFocusSink_Impl, ITfThreadMgr, ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl,
    TF_AE_NONE, TF_ANCHOR_END, TF_ANCHOR_START, TF_CONTEXT_EDIT_CONTEXT_FLAGS,
    TF_CONVERSIONMODE_NATIVE, TF_ES_ASYNCDONTCARE, TF_ES_READWRITE, TF_ES_SYNC, TF_IAS_QUERYONLY,
    TF_INPUTPROCESSORPROFILE, TF_IPSINK_FLAG_ACTIVE, TF_PROFILETYPE_INPUTPROCESSOR,
    TF_PROFILETYPE_KEYBOARDLAYOUT, TF_SELECTION, TF_SELECTIONSTYLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GA_ROOT, GUITHREADINFO, GetAncestor, GetClassNameW, GetForegroundWindow,
    GetGUIThreadInfo, SetForegroundWindow,
};
use windows::core::{BOOL, Error, GUID, HRESULT, Interface, PCWSTR, Ref, Result, implement, w};

use super::LANGID;
use super::candidates;
use super::display;
use super::registration::category_manager;
use crate::fixed_tsf;
use crate::key::{self, KeyboardState};
use crate::plan::{self, CompositionAction, RangePlan};
use crate::profile_filter;
use crate::store;

const PHONETIC_ID: &str = dispatch::PHONETIC_LAYOUT_ID;
/// How long a programmatic profile switch ignores intermediate activations.
const PENDING_PROFILE_SETTLE: Duration = Duration::from_millis(1500);

/// The TSF modifier bits for the pressed modifiers (`TF_MOD_*`).
///
/// Only the generic bits are set: no decision here looks at the left or right
/// variant, and leaving them out keeps Ctrl+Alt equal to AltGr.
pub(crate) fn modifier_bits(shift: bool, ctrl: bool, alt: bool, win: bool) -> u32 {
    let mut bits = 0;
    if shift {
        bits |= 0x0001;
    }
    if ctrl {
        bits |= 0x0002;
    }
    if alt {
        bits |= 0x0004;
    }
    if win {
        bits |= 0x0008;
    }
    bits
}

/// Whether a key may be translated with `ToUnicodeEx`.
///
/// `ToUnicodeEx` is a stateful call. Asking the layout about a shortcut is
/// pointless, because the application owns the key, but asking about a dead
/// key can leave an accent behind and asking twice can reorder two dead keys.
/// The service therefore translates only keys that are not shortcuts and that
/// a layout can map.
pub(crate) fn shortcut_allowed(vk: u32, modifiers: u32) -> bool {
    if modifiers & 0x0008 != 0 {
        // The Windows key belongs to the shell.
        return false;
    }
    if modifiers & 0x0002 != 0 {
        // Ctrl is a shortcut modifier. Ctrl+Backspace is the one exception:
        // inside a composition it removes the word, and outside one it goes
        // back to the application, which does the same thing.
        return vk == 0x08 || (modifiers & 0x0004 != 0 && printable(vk));
    }
    if modifiers & 0x0004 != 0 {
        // Plain Alt opens menus; only the editing keys keep meaning.
        return matches!(vk, 0x1B | 0x08 | 0x2E);
    }
    printable(vk)
}

/// Whether a key moves the caret or ends a fixed-layout word.
pub(crate) fn is_caret_key(vk: u32) -> bool {
    matches!(
        vk,
        0x21 // PageUp
            | 0x22 // PageDown
            | 0x23 // End
            | 0x24 // Home
            | 0x25 // Left
            | 0x26 // Up
            | 0x27 // Right
            | 0x28 // Down
            | 0x2D // Insert
            | 0x2E // Delete
    )
}

/// Whether a fixed layout must see this key only to end its word state.
///
/// The fixed engines keep a whole word in a simulator so a later key can
/// reorder it. A caret key or Tab leaves that word behind, so the shell
/// forwards the key to the engine and still lets the host perform it.
pub(crate) fn fixed_boundary_key(vk: u32, keyboard: KeyboardState) -> bool {
    is_caret_key(vk) || (vk == 0x09 && !keyboard.ctrl && !keyboard.alt && !keyboard.win)
}

/// Whether the fixed-layout test phase claims a key.
///
/// Boundary and navigation keys are never claimed here. If the test phase
/// claims a key that `OnKeyDown` later refuses, TSF eats the key with no edit
/// behind it, which is what froze arrows, Tab and Space in fixed layouts.
pub(crate) fn fixed_test_claims_key(vk: u32, modifiers: u32, _keyboard: KeyboardState) -> bool {
    if modifiers & 0x0006 == 0x0006 && vk == u32::from(b'B') {
        return false;
    }
    // Ctrl is not AltGr. Every Ctrl chord that is not an application shortcut
    // (`Ctrl+Backspace`) is the only exception `shortcut_allowed` keeps, and a
    // fixed layout must not claim it in the test phase: `OnKeyDown` only erases
    // the engine's word when one is in progress and otherwise hands the key
    // back, and claiming a key the down phase then refuses is what eats it.
    if modifiers & 0x0002 != 0 && modifiers & 0x0004 == 0 {
        return false;
    }
    shortcut_allowed(vk, modifiers)
}

/// Whether a virtual key is unassigned and must never end a fixed-layout word.
///
/// Windows can deliver placeholder key events (for example `0xE8`) with no
/// real key behind them. They are not text, navigation or a shortcut, so the
/// fixed shell passes them through without clearing the word or the card.
pub(crate) fn is_unassigned_key(vk: u32) -> bool {
    matches!(vk, 0x00 | 0xE8)
}

/// Whether a key event is a plain Ctrl shortcut: Ctrl held, Alt (AltGr's other
/// half) not held, and the Windows key not held.
///
/// Such a chord belongs to the host application (`Ctrl+A`, `Ctrl+C`, `Ctrl+V`,
/// `Ctrl+Backspace`, …). TSF must never route it to layout conversion, inject a
/// character for it, or claim it.
pub(crate) fn is_plain_ctrl_chord(keyboard: KeyboardState) -> bool {
    keyboard.ctrl && !keyboard.alt && !keyboard.win
}

/// Whether the key is a modifier that must never end a fixed-layout word.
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

/// The keys a layout maps to text, which are the keys an IME may claim.
fn printable(vk: u32) -> bool {
    matches!(
        vk,
        0x20 // Space
            | 0x30..=0x39 // Digits
            | 0x41..=0x5A // Letters
            | 0x60..=0x6F // Numpad
            | 0xBA..=0xC0 // OEM punctuation and tilde
            | 0xDB..=0xDF // Brackets, backslash, quotes and OEM_8
            | 0xE2 // ISO extra key; backslash on many European layouts
            | 0x08 // Backspace
            | 0x0D // Enter
    )
}

/// A VARIANT holding a flag, the form the shell compartments accept.
pub(crate) fn variant_from_flag(value: bool) -> VARIANT {
    let mut variant = VARIANT::default();
    // SAFETY: the union member is written together with its type tag.
    unsafe {
        let inner = &mut *variant.Anonymous.Anonymous;
        inner.vt = VT_I4;
        inner.Anonymous.lVal = i32::from(value);
    }
    variant
}
/// A VARIANT holding a language id, the form `GUID_PROP_LANGID` accepts.
pub(crate) fn variant_from_langid(langid: u16) -> VARIANT {
    variant_from_i32(i32::from(langid))
}

/// A VARIANT holding an integer compartment value.
pub(crate) fn variant_from_i32(value: i32) -> VARIANT {
    let mut variant = VARIANT::default();
    // SAFETY: the union member is written together with its type tag.
    unsafe {
        let inner = &mut *variant.Anonymous.Anonymous;
        inner.vt = VT_I4;
        inner.Anonymous.lVal = value;
    }
    variant
}
/// A COM interface pinned to the thread TSF activated the service on.
///
/// windows 0.101 marks COM interfaces !Send and !Sync, while #[implement]
/// requires the implementation object to be both. TSF supplies the missing
/// guarantee: activation, key and focus callbacks and synchronous edit sessions
/// all arrive on the apartment thread, and Deactivate happens there too. Every
/// use of this wrapper is on that thread.
struct Apartment<T>(T);

// SAFETY: the type comment states the threading contract this wrapper relies on.
unsafe impl<T> Send for Apartment<T> {}
// SAFETY: unchanged, the value is only borrowed on the apartment thread.
unsafe impl<T> Sync for Apartment<T> {}

impl<T: Clone> Clone for Apartment<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> std::ops::Deref for Apartment<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
/// The typing state owned by one TSF edit context.
///
/// Word and other rich editors have several contexts in one document. Keeping
/// the engine session and composition here prevents a key in one context from
/// being applied to a range owned by another one.
struct ContextState {
    context: Apartment<ITfContext>,
    session: Session,
    /// The configuration version the session last applied, so a live config
    /// change rebinds it without waiting for a new activation.
    applied_version: u64,
    composition: Option<Apartment<ITfComposition>>,
    /// UTF-16 units the composition currently holds, tracked from the edits we
    /// applied. TSF offers no cheap length query, and this is exact as long as
    /// every composition edit goes through this shell.
    composition_units: u32,
    /// The text currently shown in the composition, so an update can rewrite
    /// the whole range instead of appending at its end. Word gives text
    /// appended to a collapsed range the theme Complex Script font; replacing
    /// the existing run keeps the user's custom font on punctuation and on
    /// text typed after it.
    composition_text: String,
    /// Leading host text wrapped into the composition to keep its formatting
    /// when a new word starts after ASCII punctuation.
    composition_prefix: String,
    /// The trailing character to wrap into the next composition, when the
    /// previous one ended on ASCII punctuation.
    format_anchor: Option<String>,
    /// A canonical punctuation sequence waiting for its partner key.
    pending_punctuation: Option<key::PendingPunctuation>,
    /// Whether the text-edit sink is advised on this context (R-D45).
    edit_advised: bool,
    /// The candidate list for the word being typed, kept between keys so the
    /// arrow keys move inside one list instead of rebuilding it.
    suggestion: Option<avro_core::Suggestion>,
    /// Whether the user moved the highlight with the arrow keys. Space takes
    /// the highlighted row only after an explicit move; otherwise the tables
    /// and the engine preview keep deciding the committed word.
    suggestion_moved: bool,
    /// The word the composition currently shows, once the arrow keys put
    /// something there other than what the typed keys spell. A row picked from
    /// the list replaces the word, and the next row has to be diffed against
    /// the word on screen -- not against the one the keys would produce, which
    /// is no longer there.
    previewed: Option<String>,
}

/// Everything one activation owns. Guarded by a single mutex; the text service,
/// the key sink and the edit sessions all reach it through a shared pointer.
pub(crate) struct State {
    /// Context state keyed by the identity of the TSF context.
    contexts: HashMap<usize, ContextState>,
    tid: u32,
    active: bool,
    /// The shared keyboard mode last applied to the context sessions.
    bangla_mode: bool,
    /// The thread manager of the apartment the service is active in, kept for
    /// the shell compartments the key sink writes.
    thread_mgr: Option<Apartment<ITfThreadMgr>>,
    /// Used to verify that Avro is still the active profile before a key is
    /// claimed. Windows can switch the profile without deactivating the TIP.
    profile_manager: Option<Apartment<ITfInputProcessorProfileMgr>>,
    /// The key this shell took from the host and still owes it.
    replay: Option<Replay>,
    /// The category-manager atom of the composition attribute, registered at
    /// activation. Hosts render a composition range from this value; without
    /// it an open word has no preedit style of its own.
    display_atom: Option<u32>,
    /// The popup that lists the candidates next to the caret.
    candidates: candidates::SuggestionWindow,
    /// The autocorrect entries and the words the user picked (R-D36). Shared
    /// with the commit paths so a pick is written without this lock.
    store: Arc<store::Store>,
    /// The engine state shared with the Top Bar through the Named Pipe.
    output_mode: IpcOutputMode,
    keyboard_layout: KeyboardLayout,
    /// The last UI sequence number applied.
    seq_id: u64,
    /// The last shared config version this activation reloaded for.
    seen_config_version: u64,
    /// Monotonic revision incremented on every config reload, used to refresh
    /// open sessions even when the file's own version lags the shared page.
    config_revision: u64,
    /// A session layout/output change that has not reached open sessions yet.
    engine_dirty: bool,
    /// The Windows profile the engine state represents, with the time its
    /// programmatic switch stops being considered pending.
    pending_profile: Option<(WindowsProfileKind, Instant)>,
    /// Set while the service itself is activating a Windows profile.
    syncing_from_ui: Arc<AtomicBool>,
    /// The last profile reported by the activation sink, to drop duplicates.
    last_activated: Option<WindowsProfileKind>,
    /// The UI pipe writer, shared with the activation sink.
    ipc_writer: Option<Arc<Mutex<PipeWriter>>>,
    /// Stops the UI reader thread when this activation ends.
    ipc_stop: Option<Arc<AtomicBool>>,
}

impl State {
    fn reset_context(&mut self, id: usize) {
        if let Some(mut context) = self.contexts.remove(&id) {
            context.session.reset();
        }
        // Only this context's card: another document may still be typing.
        self.candidates.hide_for(id);
    }

    fn reset_typing(&mut self) {
        for context in self.contexts.values_mut() {
            context.session.reset();
            context.composition = None;
            context.composition_units = 0;
            context.composition_text.clear();
            context.composition_prefix.clear();
            context.format_anchor = None;
            context.pending_punctuation = None;
            context.suggestion = None;
            context.suggestion_moved = false;
            context.previewed = None;
        }
        self.candidates.hide();
    }

    /// The composition whose preedit can supply the caret when the selection
    /// range has no text extent.
    pub(crate) fn composition(&self, id: usize) -> Option<ITfComposition> {
        self.contexts.get(&id).and_then(|context| {
            context
                .composition
                .as_ref()
                .map(|composition| composition.0.clone())
        })
    }
}

fn context_id(context: &ITfContext) -> usize {
    context.as_raw() as usize
}

/// The class name of a live window, if Windows answers one.
fn window_class(hwnd: HWND) -> Option<String> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut buffer = [0_u16; 64];
    // SAFETY: the buffer is 64 wide and the handle may be null.
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    let length = usize::try_from(length).ok()?;
    (length > 0).then(|| String::from_utf16_lossy(&buffer[..length]))
}

/// Whether a window class names the taskbar.
fn is_taskbar_class(class: &str) -> bool {
    matches!(class, "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// Whether a desktop top-level window (`Progman`/`WorkerW`) hosts the desktop
/// view (`SHELLDLL_DefView`) or its icon list (`SysListView32`).
fn contains_desktop_view(hwnd: HWND) -> bool {
    // SAFETY: `hwnd` is live and both class names are NUL-terminated literals.
    let defview = unsafe { FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), None) };
    if defview.is_ok_and(|child| !child.0.is_null()) {
        return true;
    }
    // SAFETY: as above.
    let list = unsafe { FindWindowExW(Some(hwnd), None, w!("SysListView32"), None) };
    list.is_ok_and(|child| !child.0.is_null())
}

/// Whether `hwnd` is the Windows desktop or taskbar rather than a text control.
///
/// The desktop (`Progman`/`WorkerW` containing the desktop view), its list view
/// (`SysListView32` whose root is the desktop) and the taskbar
/// (`Shell_TrayWnd`) own no editable document, so starting a composition there
/// only leaves a card at the screen origin.
fn is_desktop_shell_window(hwnd: HWND) -> bool {
    let Some(class) = window_class(hwnd) else {
        return false;
    };
    if is_taskbar_class(&class) {
        return true;
    }
    if matches!(class.as_str(), "Progman" | "WorkerW") {
        return contains_desktop_view(hwnd);
    }
    if matches!(class.as_str(), "SHELLDLL_DefView" | "SysListView32") {
        // SAFETY: `hwnd` is a live window handle from the focused thread.
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        return window_class(root)
            .is_some_and(|root| matches!(root.as_str(), "Progman" | "WorkerW"));
    }
    false
}

/// Whether the foreground thread is focused on the Windows desktop or another
/// non-editable shell surface.
///
/// Both `GetForegroundWindow` and `GetGUIThreadInfo`'s `hwndFocus` are
/// classified through their class names and root ancestors. A desktop icon
/// being renamed focuses an `Edit` control while `Progman` remains the
/// foreground window, so the focused control wins: only a shell surface itself
/// (or a missing focus) is treated as the desktop.
pub(crate) fn is_windows_desktop_focused() -> bool {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is writable and its size field is set.
    let focus = if unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok() {
        info.hwndFocus
    } else {
        HWND::default()
    };
    // SAFETY: the call takes no arguments and returns null when there is no
    // foreground window.
    let foreground = unsafe { GetForegroundWindow() };
    if !focus.0.is_null() {
        return is_desktop_shell_window(focus);
    }
    is_desktop_shell_window(foreground)
}

/// An activated-looking [`State`] with no contexts, for the tests that only
/// need the cleanup paths.
///
/// It owns no COM object - every handle is `None` and the popup has no window -
/// so the commit path's locks and scans run without a live host.
#[cfg(test)]
pub(crate) fn empty_state_for_tests() -> Arc<Mutex<State>> {
    Arc::new(Mutex::new(State {
        contexts: HashMap::new(),
        tid: 0,
        active: false,
        bangla_mode: true,
        thread_mgr: None,
        profile_manager: None,
        replay: None,
        display_atom: None,
        candidates: candidates::SuggestionWindow::new(),
        store: Arc::new(store::Store::default()),
        output_mode: IpcOutputMode::Unicode,
        keyboard_layout: KeyboardLayout::Phonetic,
        seq_id: 0,
        seen_config_version: avro_ipc::current_version(),
        config_revision: 0,
        engine_dirty: false,
        pending_profile: None,
        syncing_from_ui: Arc::new(AtomicBool::new(false)),
        last_activated: None,
        ipc_writer: None,
        ipc_stop: None,
    }))
}

/// Finalizes whatever the user is composing and takes the candidate card away.
///
/// This is the one answer to every "the user moved on" signal: an outside click
/// (R-D45), a focus change, a popped context, or a host that ended the
/// composition itself. It is **idempotent**: the work is the contexts that
/// still own a composition, and the first call clears them, so a host that also
/// runs `TerminateComposition` or `OnEndEdit` a moment later finds nothing left
/// to do and cannot double-commit.
///
/// `id` limits the work to one context; `None` means every context, which is
/// what a focus change wants.
///
/// The engine's word is forgotten *before* the end sessions run. A session that
/// still believed it was composing is what leaves a host stuck in preedit with
/// an orphaned card over the next widget.
pub(crate) fn commit_and_dismiss(service: &Weak<Mutex<State>>, id: Option<usize>) {
    let Some(state) = service.upgrade() else {
        return;
    };
    let (targets, tid) = {
        let mut guard = lock(&state);
        let tid = guard.tid;
        let mut targets = Vec::new();
        for (context_key, context) in guard.contexts.iter_mut() {
            if id.is_some_and(|want| want != *context_key) {
                continue;
            }
            let composing = context.composition.is_some();
            context.session.reset();
            context.pending_punctuation = None;
            context.suggestion = None;
            context.suggestion_moved = false;
            context.previewed = None;
            if composing {
                targets.push((*context_key, context.context.clone()));
            }
        }
        (targets, tid)
    };
    for (context_key, context) in targets {
        // Synchronous first: the click or the focus change is about to move the
        // host's caret, and the composition has to be closed before that.
        // `TF_ES_ASYNCDONTCARE` is the fallback for a host that refuses a
        // synchronous session from a mouse message, which Word does.
        if !request_plan(&state, &context.0, tid, end_plan()) {
            let _ = request_plan_queued(&state, &context.0, tid, end_plan());
        }
        // A successful session has already cleared these as it ended the
        // composition. If both were refused, the tracking is stale now - the
        // engine's word is gone and the host is about to move on - so it is
        // cleared here rather than left to make the next key think a
        // composition is still open.
        {
            let mut guard = lock(&state);
            if let Some(context_state) = guard.contexts.get_mut(&context_key) {
                context_state.composition = None;
                context_state.composition_units = 0;
                context_state.composition_text.clear();
                context_state.composition_prefix.clear();
                context_state.format_anchor = None;
            }
            guard.candidates.hide_for(context_key);
        }
    }
    if id.is_none() {
        // Nothing composing, but the card may still be up for a context that
        // was already cleaned: take it away anyway.
        lock(&state).candidates.hide();
    }
}

/// Whether Avro is the profile Windows currently has selected for keyboards.
///
/// A TIP can stay activated in an application after Win+Space selects another
/// profile. The taskbar then truthfully shows the new selection, but a stale
/// key sink would still type Bengali. Every claim therefore checks the live
/// TSF profile instead of trusting activation state alone.
fn avro_profile_is_active(state: &State) -> bool {
    let Some(manager) = state.profile_manager.as_ref() else {
        return false;
    };
    let mut profile = TF_INPUTPROCESSORPROFILE::default();
    // SAFETY: the manager is live and the output structure is writable.
    unsafe {
        manager
            .0
            .GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile)
    }
    .is_ok()
        && profile_filter::identify_tsf_profile(&profile).is_some()
}

fn lock(state: &Arc<Mutex<State>>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn mode_from_bangla(is_bangla: bool) -> KeyboardMode {
    if is_bangla {
        KeyboardMode::Bangla
    } else {
        KeyboardMode::SysDefault
    }
}

fn new_session(
    learned: &avro_core::LearnedWords,
    store: &store::Store,
    bangla_mode: bool,
    output_mode: IpcOutputMode,
) -> Session {
    let layout = Layout::new(LayoutId::from(PHONETIC_ID), "Avro Phonetic");
    let mut session = Session::new(layout).expect("the phonetic layout is always valid");
    // The stored configuration drives the active layout, style, flags and ANSI
    // mappings; the active Windows profile decides the output mode.
    store.apply_to(&mut session);
    apply_engine_state(&mut session, output_mode);
    // Follow the shared Top Bar mode, defaulting to Bangla so an activated
    // input method starts ready to type Bengali.
    session.set_keyboard_mode(mode_from_bangla(bangla_mode));
    // Hosts create a context per document, so each one is born with the words
    // the profile has learned so far (R-D44); a later pick updates this session
    // and the shared store together.
    session.set_learned_words(learned.clone());
    session
}

/// Applies the output mode from the active Windows profile.
///
/// The active layout comes from the shared configuration (the user's Top Bar
/// choice), so a phonetic or fixed selection is never overwritten here.
fn apply_engine_state(session: &mut Session, output_mode: IpcOutputMode) {
    session.set_mode(match output_mode {
        IpcOutputMode::Ansi => avro_core::OutputMode::Ansi,
        IpcOutputMode::Unicode | IpcOutputMode::English => avro_core::OutputMode::Unicode,
    });
}

/// Resets the UI-sync guard even if the activation call returns early or panics.
struct SyncGuard<'a>(&'a AtomicBool);

impl<'a> SyncGuard<'a> {
    fn enter(flag: &'a AtomicBool) -> Self {
        flag.store(true, AtomicOrdering::SeqCst);
        Self(flag)
    }
}

impl Drop for SyncGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, AtomicOrdering::SeqCst);
    }
}

/// Sends a message to the UI without holding the state lock.
fn send_to_ui(writer: &Option<Arc<Mutex<PipeWriter>>>, message: &IpcMessage) -> bool {
    let Some(writer) = writer else {
        return false;
    };
    let mut writer = writer.lock().unwrap_or_else(|poison| poison.into_inner());
    writer.send(message).is_ok()
}

/// Asks the UI for the current engine state, used when a document gains focus.
fn query_ui_state(state: &Arc<Mutex<State>>) {
    let (writer, seq_id) = {
        let state = lock(state);
        (state.ipc_writer.clone(), state.seq_id)
    };
    let _ = send_to_ui(&writer, &IpcMessage::QueryCurrentState { seq_id });
}

/// Activates the target Windows profile while suppressing its activation echo.
fn activate_windows_profile(
    manager: &ITfInputProcessorProfileMgr,
    kind: WindowsProfileKind,
    syncing: &AtomicBool,
) -> bool {
    let _guard = SyncGuard::enter(syncing);
    profile_filter::activate_on_manager(manager, kind).is_ok()
}

/// Activates the pending Windows profile from the TSF apartment thread.
fn activate_pending_profile(state: &Arc<Mutex<State>>, kind: WindowsProfileKind) {
    let (manager, flag) = {
        let state = lock(state);
        let Some(manager) = state.profile_manager.as_ref() else {
            return;
        };
        (manager.0.clone(), Arc::clone(&state.syncing_from_ui))
    };
    let activated = activate_windows_profile(&manager, kind, &flag);
    let mut state = lock(state);
    if state
        .pending_profile
        .is_some_and(|(pending, _)| pending == kind)
    {
        state.pending_profile = None;
        if activated {
            state.last_activated = Some(kind);
        }
    }
}

/// Applies an engine state received from the UI. Only an explicit UI change
/// activates the target Windows profile; a sync response updates the engine
/// state without overriding the user's current Windows selection.
fn apply_ui_engine_state(
    state: &Arc<Mutex<State>>,
    incoming_seq: Option<u64>,
    output_mode: IpcOutputMode,
    keyboard_layout: KeyboardLayout,
    kind: WindowsProfileKind,
    activate_profile: bool,
) {
    {
        let mut state = lock(state);
        if !state.active {
            return;
        }
        if let Some(seq_id) = incoming_seq
            && seq_id < state.seq_id
        {
            return;
        }
        if let Some(seq_id) = incoming_seq {
            state.seq_id = seq_id;
        }
        let changed = state.output_mode != output_mode || state.keyboard_layout != keyboard_layout;
        state.output_mode = output_mode;
        state.keyboard_layout = keyboard_layout;
        state.bangla_mode = output_mode != IpcOutputMode::English;
        if changed {
            state.engine_dirty = true;
        }
        if activate_profile {
            state.pending_profile = Some((kind, Instant::now() + PENDING_PROFILE_SETTLE));
        }
    }
    avro_ipc::publish_keyboard_mode(output_mode != IpcOutputMode::English);
}

/// Spawns the pipe reader that receives Top Bar state changes.
fn start_ipc_worker(state: Arc<Mutex<State>>, stop: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new()
        .name(String::from("avro-tsf-ipc"))
        .spawn(move || {
            while !stop.load(AtomicOrdering::SeqCst) {
                let Ok(client) = PipeClient::connect() else {
                    std::thread::sleep(Duration::from_millis(400));
                    continue;
                };
                if stop.load(AtomicOrdering::SeqCst) {
                    break;
                }
                let (mut reader, writer) = client.split();
                let writer = Arc::new(Mutex::new(writer));
                let query_seq = {
                    let mut state = lock(&state);
                    if stop.load(AtomicOrdering::SeqCst) {
                        break;
                    }
                    state.ipc_writer = Some(Arc::clone(&writer));
                    state.seq_id
                };
                let _ = send_to_ui(
                    &Some(Arc::clone(&writer)),
                    &IpcMessage::QueryCurrentState { seq_id: query_seq },
                );
                loop {
                    match reader.recv_stoppable(&stop) {
                        Ok(message) => {
                            if stop.load(AtomicOrdering::SeqCst) {
                                break;
                            }
                            match message {
                                IpcMessage::SetEngineStateFromUi {
                                    seq_id,
                                    output_mode,
                                    keyboard_layout,
                                    target_profile,
                                } => apply_ui_engine_state(
                                    &state,
                                    Some(seq_id),
                                    output_mode,
                                    keyboard_layout,
                                    target_profile,
                                    true,
                                ),
                                IpcMessage::SyncStateResponse {
                                    seq_id,
                                    output_mode,
                                    keyboard_layout,
                                } => {
                                    let target =
                                        resolve_target_profile(output_mode, keyboard_layout);
                                    apply_ui_engine_state(
                                        &state,
                                        Some(seq_id),
                                        output_mode,
                                        keyboard_layout,
                                        target,
                                        false,
                                    );
                                }
                                IpcMessage::QueryCurrentState { .. } => {
                                    let (seq_id, output_mode, keyboard_layout) = {
                                        let state = lock(&state);
                                        (state.seq_id, state.output_mode, state.keyboard_layout)
                                    };
                                    let _ = send_to_ui(
                                        &Some(Arc::clone(&writer)),
                                        &IpcMessage::SyncStateResponse {
                                            seq_id,
                                            output_mode,
                                            keyboard_layout,
                                        },
                                    );
                                }
                                IpcMessage::WindowsProfileActivated { .. } => {}
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => break,
                        Err(_) => break,
                    }
                }
                let cleared = {
                    let mut state = lock(&state);
                    if state
                        .ipc_writer
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(current, &writer))
                    {
                        state.ipc_writer = None;
                        true
                    } else {
                        false
                    }
                };
                if cleared {
                    commit_and_dismiss(&Arc::downgrade(&state), None);
                }
            }
        });
}

/// Records a Windows profile activation observed by the activation sink.
fn handle_activation_event(state: &Arc<Mutex<State>>, kind: WindowsProfileKind, seq_hint: u64) {
    let (send, seq_id) = {
        let mut state = lock(state);
        if !state.active || state.syncing_from_ui.load(AtomicOrdering::SeqCst) {
            return;
        }
        state.seq_id = state.seq_id.max(seq_hint);
        // This callback answers our own UI-requested activation: record it
        // without echoing the state back to the UI.
        if let Some((expected, deadline)) = state.pending_profile {
            if Instant::now() >= deadline {
                state.pending_profile = None;
            } else if kind == expected {
                state.pending_profile = None;
                state.last_activated = Some(kind);
                return;
            } else {
                return;
            }
        }
        if state.last_activated == Some(kind) {
            return;
        }
        state.last_activated = Some(kind);
        state.pending_profile = None;
        let (output_mode, keyboard_layout) =
            apply_activated_profile(state.output_mode, state.keyboard_layout, kind);
        state.output_mode = output_mode;
        state.keyboard_layout = keyboard_layout;
        state.bangla_mode = output_mode != IpcOutputMode::English;
        state.engine_dirty = true;
        (state.ipc_writer.clone(), state.seq_id)
    };
    avro_ipc::publish_keyboard_mode(kind != WindowsProfileKind::SystemEnglish);
    if send.is_some() {
        let message = IpcMessage::WindowsProfileActivated {
            seq_id,
            activated_profile: kind,
        };
        let _ = send_to_ui(&send, &message);
    }
}

/// Records the row the user picked: the pick table, the learned store, and the
/// learned file.
///
/// The engine's own copy of the store is updated by the caller that holds the
/// context; this is the shared one every later context is seeded from, and the
/// file write happens on a background thread because a commit is inside a key
/// callback (R-D36, R-D44).
fn remember_pick(store: &Arc<store::Store>, keys: &str, word: &str) {
    store.record_pick(keys, word);
    if let Some(json) = store.learn(keys, word) {
        if let Some(path) = store::learned_path() {
            store::save_learned_async(path, json);
        }
    }
}

/// The activation-time resources that must be unadvised in reverse order.
#[derive(Default)]
struct Lifecycle {
    active: bool,
    tid: u32,
    thread_mgr: Option<Apartment<ITfThreadMgr>>,
    keystroke: Option<Apartment<ITfKeystrokeMgr>>,
    source: Option<Apartment<ITfSource>>,
    key_sink: Option<Apartment<ITfKeyEventSink>>,
    event_cookie: Option<u32>,
    focus_cookie: Option<u32>,
    /// The compartment publication left for after the lock is released.
    pending_compartments: Option<(Apartment<ITfThreadMgr>, u32, bool)>,
}

const fn end_plan() -> RangePlan {
    RangePlan {
        erase: 0,
        insert: String::new(),
        composition: CompositionAction::End,
        pass_to_host: false,
        anchor: false,
    }
}

/// A plan for standalone punctuation or a symbol typed outside a word.
///
/// It runs in a short composition so `ITfRange::SetText` writes the character
/// in the same run as the adjacent Bengali text, stamps `GUID_PROP_LANGID`
/// before ending the composition, and collapses the caret to `TF_ANCHOR_END`.
fn transient_plan(text: String) -> RangePlan {
    RangePlan {
        erase: 0,
        insert: text,
        composition: CompositionAction::Transient,
        pass_to_host: false,
        anchor: true,
    }
}

/// The word the composition shows at its end, in the session's output mode.
///
/// This is the row an arrow key previewed when one did, and the engine's own
/// rendering of the typed keys otherwise. It is what the user is looking at,
/// which is the only thing a replacement may measure itself against.
fn displayed_word(context: &ContextState) -> Option<String> {
    let word = context
        .previewed
        .clone()
        .or_else(|| context.session.preview())?;
    Some(rendered(&context.session, &word))
}

/// The UTF-16 units a commit replaces at the end of the composition.
///
/// The word the user sees is what goes. Measuring the typed keys' preview
/// instead is what grew a leftover prefix into the document: after an arrow
/// previewed `আমহাঁড়ি` the keys still spell `আমার`, so a commit that erased
/// four units left `আমহ` in front of the chosen row and the document read
/// `আমহআমহাঁড়ি`. A word longer than the composition, or no word at all, falls
/// back to the whole composition, so the erase can never reach past it.
#[must_use]
pub(super) fn committed_word_units(shown: Option<&str>, composition_units: u32) -> u32 {
    let Some(shown) = shown else {
        return composition_units;
    };
    let units = units(shown);
    if units == 0 || units > composition_units {
        composition_units
    } else {
        units
    }
}

/// [`committed_word_units`] for the context `id`, read from the state.
fn displayed_word_units(state: &Arc<Mutex<State>>, id: usize) -> u32 {
    let state = lock(state);
    state.contexts.get(&id).map_or(0, |context| {
        committed_word_units(
            displayed_word(context).as_deref(),
            context.composition_units,
        )
    })
}

/// The single edit a candidate commit applies.
///
/// The word the composition shows is replaced in the composition's own range
/// and the composition ends in the same edit, so the host never sees a
/// half-replaced word and never has to move its caret between two sessions.
/// `insert` is the chosen text already rendered for the session's output mode,
/// plus the space a Space key would have typed.
#[must_use]
pub(super) fn commit_plan(erase: u32, insert: String) -> RangePlan {
    RangePlan {
        erase,
        insert,
        composition: CompositionAction::Commit,
        pass_to_host: false,
        anchor: false,
    }
}

/// The edit that shows `text` in the composition instead of the typed word.
///
/// The composition is the word in progress, and the list's highlight is what a
/// commit would leave behind, so an arrow key is a preview: replace the units
/// the composition shows for the word with the chosen row, measured on the
/// rendered strings, so a Bijoy (ANSI) session erases Bijoy bytes rather than
/// Unicode units.
///
/// The erase is counted against the word the composition *shows*, which after
/// one arrow is no longer the word the keys spell: pressing the arrow again
/// must replace that row, not append the next one to it.
///
/// The engine's key buffer is not touched: the typed keys still name the word,
/// so Space and Enter commit and record the pick exactly as before.
fn preview_plan(context: &ContextState, text: &str) -> Option<(String, RangePlan)> {
    if context.composition_units == 0 {
        return None;
    }
    // What the composition holds right now: the row an earlier arrow put
    // there, or the word the keys spell when no arrow has run yet.
    let shown = displayed_word(context)?;
    let wanted = rendered(&context.session, text);
    // Only the word in progress is the service's to rewrite; the units before
    // it belong to earlier words in the same composition.
    if units(&shown) > context.composition_units {
        return None;
    }
    let plan = preview_replacement(&shown, &wanted)?;
    // The engine adopts the word in Unicode order even in a Bijoy session: only
    // the erase count and the on-screen text are rendered.
    Some((text.to_owned(), plan))
}

/// The edit that turns `shown` into `wanted`: erase the whole word, type the
/// row.
///
/// The whole word goes, not only the part that differs. Keeping the shared
/// prefix makes the edit a pure insertion at the word's end whenever the row
/// starts with what is already there (`আমার` to `আমারই`), and a host that puts
/// that insertion slightly off keeps the typed word on screen: choosing
/// `আমহাঁড়ি` then left `আমহ` in front of the new word. Replacing the word
/// covers the text the user is looking at, so a row can never be appended to
/// the word it was meant to replace.
#[must_use]
pub(super) fn preview_replacement(shown: &str, wanted: &str) -> Option<RangePlan> {
    if shown == wanted {
        // The row already is what the composition shows.
        return None;
    }
    Some(RangePlan {
        // Erase counts are UTF-16 units, the unit TSF ranges and the engine
        // both use, so a surrogate pair is two of them.
        erase: units(shown),
        insert: wanted.to_owned(),
        composition: CompositionAction::Update,
        pass_to_host: false,
        anchor: false,
    })
}

/// A string's length in UTF-16 code units, the unit the engine erases in.
fn units(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}

/// Drops `count` UTF-16 code units from the end of `text`.
fn truncate_units(text: &mut String, count: u32) {
    let keep = text.encode_utf16().count().saturating_sub(count as usize);
    let mut units = 0usize;
    let mut cut = 0usize;
    for (index, ch) in text.char_indices() {
        let width = ch.len_utf16();
        if units + width > keep {
            break;
        }
        units += width;
        cut = index + ch.len_utf8();
    }
    text.truncate(cut);
}

/// The trailing character of a composition whose formatting Word drops when
/// the next composition starts after ASCII punctuation.
fn format_anchor(text: &str) -> Option<String> {
    let last = text.chars().last()?;
    let punctuation = text.trim_end_matches(' ').chars().last()?;
    (punctuation.is_ascii() && !punctuation.is_ascii_alphanumeric()).then(|| last.to_string())
}

/// What the shell has on screen for `text` in the session's output mode.
///
/// A Bijoy session stores the same word as Bijoy bytes, and the erase counts
/// are measured in those bytes, so a row taken from the list has to be rendered
/// the same way before it can be diffed against the composition.
fn rendered(session: &Session, text: &str) -> String {
    session.render_output(text)
}

/// The TSF text input processor.
///
/// The same object is the display attribute provider: a host that draws a
/// composition asks the class for the attribute the service put on the range.
#[implement(
    ITfTextInputProcessorEx,
    ITfTextInputProcessor,
    ITfDisplayAttributeProvider
)]
pub(crate) struct TextService {
    state: Arc<Mutex<State>>,
    lifecycle: Mutex<Lifecycle>,
}

impl TextService {
    pub(crate) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                contexts: HashMap::new(),
                tid: 0,
                active: false,
                bangla_mode: avro_ipc::keyboard_mode_or_bangla(),
                thread_mgr: None,
                profile_manager: None,
                replay: None,
                display_atom: None,
                candidates: candidates::SuggestionWindow::new(),
                store: Arc::new(store::Store::default()),
                output_mode: IpcOutputMode::Unicode,
                keyboard_layout: KeyboardLayout::Phonetic,
                seq_id: 0,
                seen_config_version: avro_ipc::current_version(),
                config_revision: 0,
                engine_dirty: false,
                pending_profile: None,
                syncing_from_ui: Arc::new(AtomicBool::new(false)),
                last_activated: None,
                ipc_writer: None,
                ipc_stop: None,
            })),
            lifecycle: Mutex::new(Lifecycle::default()),
        }
    }

    /// Advises the sinks and publishes the shell compartments.
    ///
    /// `read_only` is the `ActivateEx` flag a secure desktop sets: nothing is
    /// registered there, because a password field must never see an engine key.
    fn activate(&self, thread_mgr: Ref<'_, ITfThreadMgr>, tid: u32, read_only: bool) -> Result<()> {
        let thread_mgr = thread_mgr.ok()?;
        let ipc_stop = Arc::new(AtomicBool::new(false));
        let mut reconcile = None;
        {
            let mut life = self
                .lifecycle
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if life.active {
                return Ok(());
            }

            let keystroke: ITfKeystrokeMgr = thread_mgr.cast()?;
            let profiles: windows::Win32::UI::TextServices::ITfInputProcessorProfiles =
                // SAFETY: the profile manager is a registered in-process COM class.
                unsafe { CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)? };
            let profile_manager: ITfInputProcessorProfileMgr = profiles.cast()?;
            let initial_kind = {
                let mut profile = TF_INPUTPROCESSORPROFILE::default();
                // SAFETY: the manager is live and the output record is writable.
                unsafe { profile_manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile) }
                    .ok()
                    .and_then(|()| profile_filter::identify_tsf_profile(&profile))
                    .map(profile_filter::AvroProfileId::kind)
            };
            let key_sink: ITfKeyEventSink = EventSink::new(self.state.clone()).into();
            // SAFETY: the thread manager and tid identify this activation.
            unsafe { keystroke.AdviseKeyEventSink(tid, &key_sink, true)? };

            let source: ITfSource = match thread_mgr.cast() {
                Ok(source) => source,
                Err(error) => {
                    // SAFETY: balanced with the successful advise above.
                    let _ = unsafe { keystroke.UnadviseKeyEventSink(tid) };
                    return Err(error);
                }
            };
            let thread_sink: ITfThreadMgrEventSink = EventSink::new(self.state.clone()).into();
            let focus_sink: ITfThreadFocusSink = EventSink::new(self.state.clone()).into();
            let thread_unknown = thread_sink.cast::<windows::core::IUnknown>()?;
            let focus_unknown = focus_sink.cast::<windows::core::IUnknown>()?;
            // SAFETY: both objects implement the interface named by the iid
            // and stay referenced by the thread manager for the cookie's life.
            let event_cookie =
                unsafe { source.AdviseSink(&ITfThreadMgrEventSink::IID, &thread_unknown)? };
            // SAFETY: as above.
            let focus_cookie =
                match unsafe { source.AdviseSink(&ITfThreadFocusSink::IID, &focus_unknown) } {
                    Ok(cookie) => cookie,
                    Err(error) => {
                        // SAFETY: undo both partial advises and the key sink.
                        unsafe {
                            let _ = source.UnadviseSink(event_cookie);
                            let _ = keystroke.UnadviseKeyEventSink(tid);
                        }
                        return Err(error);
                    }
                };
            let monitor = match attach_activation_monitor(tid, &source, &self.state) {
                Ok(monitor) => monitor,
                Err(error) => {
                    // SAFETY: undo the advises and the key sink made above.
                    unsafe {
                        let _ = source.UnadviseSink(focus_cookie);
                        let _ = source.UnadviseSink(event_cookie);
                        let _ = keystroke.UnadviseKeyEventSink(tid);
                    }
                    return Err(error);
                }
            };

            // The candidate window and the system's fonts are built here,
            // while the service starts, rather than on the first suggestion's
            // keystroke: a first keystroke must not wait for a font scan.
            lock(&self.state).candidates.prewarm(&self.state, tid);

            let mut state = lock(&self.state);
            state.active = true;
            state.tid = tid;
            state.thread_mgr = Some(Apartment(thread_mgr.clone()));
            state.profile_manager = Some(Apartment(profile_manager));
            // The user's tables are read once per activation, so a file edited
            // while the service sat idle is honoured on the next one.
            state.store.reload(store::default_dir());
            state.seen_config_version = avro_ipc::current_version();
            state.config_revision = 0;
            state.bangla_mode = avro_ipc::keyboard_mode_or_bangla();
            state.output_mode = if state.bangla_mode {
                IpcOutputMode::Unicode
            } else {
                IpcOutputMode::English
            };
            state.keyboard_layout = KeyboardLayout::Phonetic;
            if let Some(kind) = initial_kind {
                let (output_mode, keyboard_layout) =
                    apply_activated_profile(state.output_mode, state.keyboard_layout, kind);
                state.output_mode = output_mode;
                state.keyboard_layout = keyboard_layout;
                state.bangla_mode = output_mode != IpcOutputMode::English;
                reconcile = Some((kind, Arc::clone(&monitor)));
            }
            state.seq_id = monitor.seq_id.load(AtomicOrdering::SeqCst);
            state.engine_dirty = false;
            state.pending_profile = None;
            state.last_activated = initial_kind;
            state.ipc_writer = None;
            state.ipc_stop = Some(Arc::clone(&ipc_stop));
            // The host reads this atom from GUID_PROP_ATTRIBUTE and asks the
            // display attribute manager for the style it names. The atom is
            // only valid in this process, which is the host's own: a TSF text
            // service is loaded into the document's process.
            state.display_atom = category_manager()
                // SAFETY: the attribute id is a constant in this module.
                .ok()
                .and_then(|categories| {
                    unsafe { categories.RegisterGUID(&display::ATTRIBUTE) }.ok()
                });

            life.active = true;
            life.tid = tid;
            life.thread_mgr = Some(Apartment(thread_mgr.clone()));
            life.keystroke = Some(Apartment(keystroke));
            life.source = Some(Apartment(source));
            life.key_sink = Some(Apartment(key_sink));
            life.event_cookie = Some(event_cookie);
            life.focus_cookie = Some(focus_cookie);
            life.pending_compartments = Some((Apartment(thread_mgr.clone()), tid, read_only));
        }

        if let Some((kind, monitor)) = reconcile {
            avro_ipc::publish_keyboard_mode(kind != WindowsProfileKind::SystemEnglish);
            monitor.send_windows_profile(kind);
        }

        start_ipc_worker(Arc::clone(&self.state), Arc::clone(&ipc_stop));

        // The language-bar compartments are published outside the lock. A
        // document that opens during activation asks for the same manager
        // through the thread manager, so holding the activation lock across
        // the call would let the two waits meet.
        let pending = {
            let mut life = self
                .lifecycle
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            life.pending_compartments.take()
        };
        if let Some((thread_mgr, tid, read_only)) = pending {
            self.publish_compartments(&thread_mgr, tid, read_only)?;
        }
        Ok(())
    }

    fn deactivate(&self) -> Result<()> {
        let mut life = self
            .lifecycle
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if !life.active {
            return Ok(());
        }
        if let Some(thread_mgr) = life.thread_mgr.as_ref() {
            // The shell compartments are closed before the keys stop flowing,
            // so the language bar never reports an IME that is already gone.
            self.clear_compartments(thread_mgr, life.tid);
        }
        if let Some(keystroke) = life.keystroke.as_ref() {
            // SAFETY: this is the object advised in activate(), still alive.
            unsafe {
                let _ = keystroke.UnadviseKeyEventSink(life.tid);
            }
        }
        let source = life.source.as_ref().cloned();
        let event_cookie = life.event_cookie.take();
        let focus_cookie = life.focus_cookie.take();
        if let Some(source) = source {
            // SAFETY: cookies came from this source and are unadvised once.
            unsafe {
                if let Some(cookie) = event_cookie {
                    let _ = source.UnadviseSink(cookie);
                }
                if let Some(cookie) = focus_cookie {
                    let _ = source.UnadviseSink(cookie);
                }
            }
        }
        life.active = false;
        life.tid = 0;
        life.thread_mgr = None;
        life.keystroke = None;
        life.source = None;
        life.key_sink = None;

        // Every document may still hold a composition: tell each one to
        // finish rather than leaving a range that no service owns. The state
        // lock must be released before a synchronous edit session asks for it.
        let (stale, tid, ipc_stop) = {
            let mut state = lock(&self.state);
            // The popup belongs to this activation: the window is destroyed on
            // the thread that made it while that thread still owns the state.
            state.candidates.destroy();
            let stale = state
                .contexts
                .values()
                .map(|context| context.context.clone())
                .collect::<Vec<_>>();
            (stale, state.tid, state.ipc_stop.take())
        };
        if let Some(stop) = ipc_stop {
            stop.store(true, AtomicOrdering::SeqCst);
        }
        for context in stale {
            let session: ITfEditSession = EditSession {
                state: self.state.clone(),
                context: context.clone(),
                plan: end_plan(),
            }
            .into();
            let _ = request_edit(&context, tid, &session);
        }
        let mut state = lock(&self.state);
        state.active = false;
        state.tid = 0;
        state.thread_mgr = None;
        state.profile_manager = None;
        state.display_atom = None;
        state.ipc_writer = None;
        state.last_activated = None;
        state.engine_dirty = false;
        state.reset_typing();
        state.contexts.clear();
        Ok(())
    }
}

impl TextService {
    /// Opens the shells' keyboard compartments and marks the IME as on.
    ///
    /// These are the values the framework and the language bar read: without
    /// them the service receives keys but the taskbar keeps claiming that no
    /// IME is running, and Alt+Shift / Ctrl+Space skip the profile.
    ///
    /// The open flag is also what a host consults before it styles a
    /// composition. A document created while the compartment still held
    /// "closed" keeps the placeholder it picked then — Word fills the range
    /// with a solid block instead of the display attribute style — so the
    /// value has to be published here, during activation. It has to be an
    /// integer: Word answers E_INVALIDARG to a boolean VARIANT and the whole
    /// activation then fails, which costs the host the very state it needs to
    /// draw the composition with the style.
    fn publish_compartments(
        &self,
        thread_mgr: &ITfThreadMgr,
        tid: u32,
        read_only: bool,
    ) -> Result<()> {
        let manager: ITfCompartmentMgr = thread_mgr.cast()?;
        let open_close = unsafe { manager.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE) }?;
        let disabled = unsafe { manager.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_DISABLED) }?;
        let conversion =
            unsafe { manager.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION) }?;

        let on = variant_from_flag(true);
        // A secure desktop is told that the ordinary keyboard is disabled, so
        // the framework does not offer the text service there.
        let off = variant_from_flag(read_only);
        // Native conversion mode tells the thread manager and the host that
        // the active profile is an input method, not an alphanumeric fallback
        // to the base keyboard layout.
        let native = variant_from_i32(TF_CONVERSIONMODE_NATIVE as i32);
        // SAFETY: all compartments exist and the values are flag VARIANTs
        // that stay alive for the calls.
        unsafe {
            open_close.SetValue(tid, &on)?;
            // Word answers E_UNEXPECTED for this compartment whichever type
            // the value carries. It only matters on a secure desktop, and
            // letting the error escape would fail activation.
            let _ = disabled.SetValue(tid, &off);
            // Some hosts reject the conversion compartment on a secure
            // desktop; a failure there must not undo the activation.
            let _ = conversion.SetValue(tid, &native);
        }
        Ok(())
    }

    /// Closes the compartments before the service goes away.
    fn clear_compartments(&self, thread_mgr: &ITfThreadMgr, tid: u32) {
        let Ok(manager) = thread_mgr.cast::<ITfCompartmentMgr>() else {
            return;
        };
        let empty = VARIANT::default();
        // SAFETY: an empty VARIANT clears the compartments that held values.
        for id in [
            GUID_COMPARTMENT_KEYBOARD_OPENCLOSE,
            GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION,
        ] {
            if let Ok(compartment) = unsafe { manager.GetCompartment(&id) } {
                unsafe {
                    let _ = compartment.SetValue(tid, &empty);
                }
            }
        }
    }
}

impl ITfTextInputProcessor_Impl for TextService_Impl {
    fn Activate(&self, ptim: Ref<'_, ITfThreadMgr>, tid: u32) -> Result<()> {
        self.activate(ptim, tid, false)
    }

    fn Deactivate(&self) -> Result<()> {
        TextService::deactivate(self)
    }
}

impl ITfTextInputProcessorEx_Impl for TextService_Impl {
    fn ActivateEx(&self, ptim: Ref<'_, ITfThreadMgr>, tid: u32, flags: u32) -> Result<()> {
        // TF_TMF_IMMERSIVEMODE is 0x40000000.
        let read_only = flags & 0x4000_0000 != 0;
        self.activate(ptim, tid, read_only)
    }
}

impl ITfDisplayAttributeProvider_Impl for TextService_Impl {
    fn EnumDisplayAttributeInfo(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        Ok(display::AttributeEnumerator::new().into())
    }

    fn GetDisplayAttributeInfo(&self, guid: *const GUID) -> Result<ITfDisplayAttributeInfo> {
        if guid.is_null() {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        // SAFETY: the caller supplied a readable attribute id, as the
        // interface contract requires.
        if unsafe { *guid } != display::ATTRIBUTE {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        Ok(display::AttributeInfo.into())
    }
}

/// The per-thread profile monitor that stays advised for the life of a host.
///
/// A TSF text service is deactivated when Windows selects another profile, so
/// its own activation callback would never see the profile that replaced it.
/// The monitor keeps the activation sink advised past `Deactivate` and owns
/// its UI bridge, letting a third-party profile stand Avro down without
/// touching that selection.
struct ActivationMonitor {
    state: Mutex<Option<Weak<Mutex<State>>>>,
    seq_id: AtomicU64,
    writer: Mutex<Option<Arc<Mutex<PipeWriter>>>>,
    standby_pending: AtomicBool,
}

impl ActivationMonitor {
    fn new() -> Self {
        Self {
            state: Mutex::new(None),
            seq_id: AtomicU64::new(0),
            writer: Mutex::new(None),
            standby_pending: AtomicBool::new(false),
        }
    }

    fn set_active(&self, state: &Arc<Mutex<State>>) {
        *self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(Arc::downgrade(state));
        self.standby_pending.store(false, AtomicOrdering::SeqCst);
    }

    fn active_state(&self) -> Option<Arc<Mutex<State>>> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .as_ref()
            .and_then(Weak::upgrade)
    }

    fn observe_seq(&self, seq_id: u64) {
        let mut current = self.seq_id.load(AtomicOrdering::SeqCst);
        while seq_id > current {
            match self.seq_id.compare_exchange(
                current,
                seq_id,
                AtomicOrdering::SeqCst,
                AtomicOrdering::SeqCst,
            ) {
                Ok(_) => break,
                Err(observed) => current = observed,
            }
        }
    }

    fn send_windows_profile(&self, kind: WindowsProfileKind) {
        let seq_id = self.seq_id.load(AtomicOrdering::SeqCst);
        let message = IpcMessage::WindowsProfileActivated {
            seq_id,
            activated_profile: kind,
        };
        let writer = self
            .writer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        if let Some(writer) = writer {
            let mut writer = writer.lock().unwrap_or_else(|poison| poison.into_inner());
            let _ = writer.send(&message);
        }
    }

    fn notify_standby(&self, keep_bangla: bool) {
        if !keep_bangla {
            avro_ipc::publish_keyboard_mode(false);
        }
        let connected = self
            .writer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .is_some();
        if connected {
            self.standby_pending.store(false, AtomicOrdering::SeqCst);
            self.send_windows_profile(WindowsProfileKind::SystemEnglish);
        } else {
            self.standby_pending.store(true, AtomicOrdering::SeqCst);
        }
    }
}

fn activation_monitors() -> &'static Mutex<HashMap<u32, Arc<ActivationMonitor>>> {
    static MONITORS: OnceLock<Mutex<HashMap<u32, Arc<ActivationMonitor>>>> = OnceLock::new();
    MONITORS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn attach_activation_monitor(
    tid: u32,
    source: &ITfSource,
    state: &Arc<Mutex<State>>,
) -> Result<Arc<ActivationMonitor>> {
    let mut monitors = activation_monitors()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if let Some(monitor) = monitors.get(&tid) {
        monitor.set_active(state);
        return Ok(Arc::clone(monitor));
    }
    let monitor = Arc::new(ActivationMonitor::new());
    monitor.set_active(state);
    let sink: ITfInputProcessorProfileActivationSink = ProfileActivationSink {
        monitor: Arc::clone(&monitor),
    }
    .into();
    let unknown = sink.cast::<windows::core::IUnknown>()?;
    // The thread manager keeps the sink alive for the process lifetime; the
    // monitor never unadvises it so it keeps observing profile changes after
    // this text service is deactivated.
    unsafe {
        source.AdviseSink(&ITfInputProcessorProfileActivationSink::IID, &unknown)?;
    }
    let worker_monitor = Arc::clone(&monitor);
    let _ = std::thread::Builder::new()
        .name(String::from("avro-tsf-monitor"))
        .spawn(move || monitor_ipc_worker(worker_monitor));
    monitors.insert(tid, Arc::clone(&monitor));
    Ok(monitor)
}

fn monitor_ipc_worker(monitor: Arc<ActivationMonitor>) {
    loop {
        let Ok(client) = PipeClient::connect() else {
            std::thread::sleep(Duration::from_millis(400));
            continue;
        };
        let (mut reader, writer) = client.split();
        let writer = Arc::new(Mutex::new(writer));
        *monitor
            .writer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(Arc::clone(&writer));
        let _ = send_to_ui(
            &Some(Arc::clone(&writer)),
            &IpcMessage::QueryCurrentState {
                seq_id: monitor.seq_id.load(AtomicOrdering::SeqCst),
            },
        );
        while let Ok(message) = reader.recv() {
            match message {
                IpcMessage::SetEngineStateFromUi { seq_id, .. }
                | IpcMessage::SyncStateResponse { seq_id, .. } => {
                    monitor.observe_seq(seq_id);
                    if monitor.standby_pending.swap(false, AtomicOrdering::SeqCst) {
                        monitor.send_windows_profile(WindowsProfileKind::SystemEnglish);
                    }
                }
                _ => {}
            }
        }
        let clear = monitor
            .writer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &writer));
        if clear {
            *monitor
                .writer
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()) = None;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

fn handle_inactive_activation(monitor: &ActivationMonitor, kind: WindowsProfileKind) {
    if kind != WindowsProfileKind::SystemEnglish {
        return;
    }
    let mut keep_bangla = false;
    if let Some(state) = monitor.active_state() {
        let mut state = lock(&state);
        if let Some((expected, deadline)) = state.pending_profile {
            if Instant::now() < deadline {
                if kind != expected {
                    return;
                }
                state.pending_profile = None;
                // ANSI also targets the native English profile; keep the
                // shared Bangla keyboard mode so the hook keeps emitting ANSI.
                keep_bangla = state.output_mode == IpcOutputMode::Ansi;
            } else {
                state.pending_profile = None;
            }
        }
    }
    monitor.notify_standby(keep_bangla);
}

/// The object advised for Windows profile activation events.
#[implement(ITfInputProcessorProfileActivationSink)]
struct ProfileActivationSink {
    monitor: Arc<ActivationMonitor>,
}

impl ITfInputProcessorProfileActivationSink_Impl for ProfileActivationSink_Impl {
    fn OnActivated(
        &self,
        dwprofiletype: u32,
        langid: u16,
        clsid: *const GUID,
        catid: *const GUID,
        guidprofile: *const GUID,
        _hkl: windows::Win32::UI::Input::KeyboardAndMouse::HKL,
        dwflags: u32,
    ) -> Result<()> {
        let hkl = _hkl;
        if dwflags & TF_IPSINK_FLAG_ACTIVE == 0 {
            return Ok(());
        }
        // SAFETY: the framework passes valid pointers for this callback.
        let (catid, clsid, guidprofile) = unsafe {
            (
                catid.as_ref().copied(),
                clsid.as_ref().copied(),
                guidprofile.as_ref().copied(),
            )
        };
        if catid.is_some_and(|catid| catid != GUID_TFCAT_TIP_KEYBOARD) {
            return Ok(());
        }
        let profile = TF_INPUTPROCESSORPROFILE {
            dwProfileType: dwprofiletype,
            langid,
            clsid: clsid.unwrap_or_else(GUID::zeroed),
            guidProfile: guidprofile.unwrap_or_else(GUID::zeroed),
            catid: catid.unwrap_or_else(GUID::zeroed),
            hklSubstitute: windows::Win32::UI::Input::KeyboardAndMouse::HKL::default(),
            dwCaps: 0,
            hkl,
            dwFlags: 0,
        };
        let kind = if let Some(id) = profile_filter::identify_tsf_profile(&profile) {
            id.kind()
        } else if clsid == Some(profile_filter::AVRO_TEXT_SERVICE_CLSID) {
            // A legacy profile under our class id is not the active Bangla
            // profile; ignore it.
            return Ok(());
        } else if dwprofiletype == TF_PROFILETYPE_INPUTPROCESSOR {
            if clsid.is_none() {
                return Ok(());
            }
            // Another input processor, such as a third-party layout, becomes
            // active. Stand Avro down without trying to switch it back.
            WindowsProfileKind::SystemEnglish
        } else if dwprofiletype == TF_PROFILETYPE_KEYBOARDLAYOUT {
            WindowsProfileKind::SystemEnglish
        } else {
            return Ok(());
        };
        let active = self.monitor.active_state();
        if let Some(state) = active
            && lock(&state).active
        {
            let seq_hint = self.monitor.seq_id.load(AtomicOrdering::SeqCst);
            handle_activation_event(&state, kind, seq_hint);
        } else {
            handle_inactive_activation(&self.monitor, kind);
        }
        Ok(())
    }
}

/// The object advised for key, thread and focus events.
#[implement(ITfKeyEventSink, ITfThreadMgrEventSink, ITfThreadFocusSink)]
struct EventSink {
    state: Arc<Mutex<State>>,
}

impl EventSink {
    fn new(state: Arc<Mutex<State>>) -> Self {
        Self { state }
    }

    /// Drops every word in progress and ends every open composition.
    ///
    /// Routed through [`commit_and_dismiss`] so a focus change, a click and a
    /// popped context all leave the host in exactly the same state.
    fn abandon(&self) {
        commit_and_dismiss(&Arc::downgrade(&self.state), None);
    }

    fn has_open_composition(&self) -> bool {
        lock(&self.state)
            .contexts
            .values()
            .any(|context_state| context_state.composition.is_some())
    }

    /// Passes every key through when the Top Bar host pipe is gone.
    ///
    /// A crashed or closed `Avro Keyboard.exe` leaves the TSF profile
    /// registered, but no UI owns the shared mode/config. Letting the host type
    /// normally is safer than swallowing keys into a dead session.
    fn pass_through_without_ui(&self) -> bool {
        let disconnected = lock(&self.state).ipc_writer.is_none();
        if disconnected && self.has_open_composition() {
            self.abandon();
        }
        disconnected
    }

    /// Reloads a published settings change and picks up a keyboard-mode switch,
    /// clearing every stale composition and candidate popup before the next key
    /// is processed.
    fn reload_config_if_changed(&self) {
        let (reload, bangla_mode, output_mode, keyboard_layout, dirty, pending) = {
            let mut state = lock(&self.state);
            if !state.active || !avro_profile_is_active(&state) {
                return;
            }
            let shared_version = avro_ipc::current_version();
            let reload =
                avro_ipc::newer_version(shared_version, state.seen_config_version).is_some();
            if reload {
                state.seen_config_version = shared_version;
                state.config_revision = state.config_revision.wrapping_add(1);
            }
            let bangla_mode = avro_ipc::keyboard_mode_or_bangla();
            let dirty = state.engine_dirty;
            let pending = match state.pending_profile {
                Some((kind, deadline)) if Instant::now() < deadline => Some(kind),
                Some(_) => {
                    state.pending_profile = None;
                    None
                }
                None => None,
            };
            if !reload && state.bangla_mode == bangla_mode && !dirty && pending.is_none() {
                return;
            }
            (
                reload,
                bangla_mode,
                state.output_mode,
                state.keyboard_layout,
                dirty,
                pending,
            )
        };
        if let Some(kind) = pending {
            activate_pending_profile(&self.state, kind);
        }
        if reload || dirty {
            commit_and_dismiss(&Arc::downgrade(&self.state), None);
        }
        let store = {
            let state = lock(&self.state);
            state.store.clone()
        };
        if reload {
            store.reload(store::default_dir());
        }
        let version = lock(&self.state).config_revision;
        let mode = mode_from_bangla(bangla_mode);
        let mut state = lock(&self.state);
        for context in state.contexts.values_mut() {
            if reload {
                store.apply_to(&mut context.session);
                context.applied_version = version;
            }
            if reload || dirty {
                apply_engine_state(&mut context.session, output_mode);
            }
            context.session.set_keyboard_mode(mode);
        }
        state.bangla_mode = bangla_mode;
        if state.output_mode == output_mode && state.keyboard_layout == keyboard_layout {
            state.engine_dirty = false;
        }
        state.candidates.hide();
    }
}

impl EventSink {
    /// Whether the popup is listing candidates for this context.
    fn list_shown(&self, id: usize) -> bool {
        let state = lock(&self.state);
        state
            .contexts
            .get(&id)
            .is_some_and(|context| context.suggestion.is_some())
    }

    /// Ends the fixed-layout word in memory when a key that belongs to the
    /// host arrives. The document keeps the typed word; the engine and the
    /// candidate card forget it.
    fn dismiss_fixed_for_key(&self, id: usize, vk: u32, keyboard: KeyboardState) {
        let mut state = lock(&self.state);
        if let Some(context) = state.contexts.get_mut(&id) {
            let event = key::event(vk, None, keyboard, Phase::Down);
            let _ = context.session.key(event);
            // Modified shortcuts can be ignored by the engine; make sure the
            // fixed word still cannot leak into the next typing run.
            if context
                .session
                .fixed_word()
                .is_some_and(|word| !word.is_empty())
            {
                context.session.reset();
            }
            context.pending_punctuation = None;
            context.suggestion = None;
            context.suggestion_moved = false;
            context.previewed = None;
        }
        state.candidates.hide_for(id);
    }

    /// The row the user explicitly moved to, which Space commits.
    ///
    /// Without an arrow move the tables still decide the word, so a fresh
    /// list does not silently replace the transliteration the user typed.
    fn highlighted_space_word(&self, id: usize) -> Option<String> {
        let state = lock(&self.state);
        let context = state.contexts.get(&id)?;
        if !context.suggestion_moved {
            return None;
        }
        context
            .suggestion
            .as_ref()?
            .selected_text()
            .map(str::to_owned)
    }

    /// Moves the highlight inside the list, repaints the popup and the preedit.
    ///
    /// The composition shows the word a commit would leave behind, so it
    /// follows the highlight: moving a row previews that row's text instead of
    /// leaving the previous word in the document.
    fn move_in_list(&self, context: &ITfContext, id: usize, tid: u32, delta: isize) -> bool {
        let next = {
            let state = lock(&self.state);
            let Some(context_state) = state.contexts.get(&id) else {
                return false;
            };
            let Some(suggestion) = context_state.suggestion.as_ref() else {
                return false;
            };
            let len = suggestion.candidates().len();
            if len < 2 {
                return false;
            }
            candidates::stepped(suggestion.selected(), delta, len)
        };
        self.select_row(context, id, tid, next)
    }

    /// Highlights one row of the list, repaints the popup and previews the row
    /// in the composition.
    ///
    /// A page flip and an arrow key both land here, so the row the user sees is
    /// the row Space commits and the row the document shows while choosing.
    fn select_row(&self, context: &ITfContext, id: usize, tid: u32, index: usize) -> bool {
        select_row_in(&self.state, context, id, tid, index)
    }

    /// Replaces the word in progress with the highlighted candidate.
    fn commit_candidate(&self, context: &ITfContext, id: usize, tid: u32) -> bool {
        self.commit_candidate_row(context, id, tid, None, "")
    }

    /// Commits one row of the list, optionally choosing it first, and appends
    /// `suffix` to the committed word in the same edit.
    ///
    /// A number-row shortcut passes `Some(index)`; Enter, Space and a click
    /// pass `None` because they already moved the highlight. Space passes
    /// `" "`, which is the space the key would have typed: writing it with the
    /// word is what keeps the host from typing a second one, and what makes
    /// the keyboard commit the same edit a mouse click makes.
    fn commit_candidate_row(
        &self,
        context: &ITfContext,
        id: usize,
        tid: u32,
        index: Option<usize>,
        suffix: &str,
    ) -> bool {
        let (selected, keys) = {
            let mut state = lock(&self.state);
            let Some(context_state) = state.contexts.get_mut(&id) else {
                return false;
            };
            let selected = {
                let Some(suggestion) = context_state.suggestion.as_mut() else {
                    return false;
                };
                if let Some(index) = index {
                    if index >= suggestion.candidates().len() {
                        return false;
                    }
                    suggestion.select(index);
                }
                suggestion.selected_text().map(str::to_owned)
            };
            let keys = context_state.session.keys().map(str::to_owned).or_else(|| {
                context_state
                    .session
                    .fixed_word()
                    .filter(|word| !word.is_empty())
            });
            (selected, keys)
        };
        let Some(text) = selected else {
            return false;
        };
        let committed = commit_candidate_text(&self.state, id, text.clone(), tid, context, suffix);
        if committed {
            if let Some(keys) = keys {
                // The row the user chose is what these keys mean from now on
                // (R-D36), and it is what the next list ranks first among the
                // Bengali rows (R-D44). Both writes happen after the state lock
                // is released.
                let store = {
                    let mut state = lock(&self.state);
                    if let Some(context_state) = state.contexts.get_mut(&id) {
                        // The context's own session, so the very next keystroke
                        // already ranks the word the user just chose.
                        context_state.session.learn_for(&keys, &text);
                    }
                    state.store.clone()
                };
                remember_pick(&store, &keys, &text);
            }
        }
        committed
    }

    /// Drops every list without touching the composition.
    fn clear_candidates(&self) {
        clear_candidates(&self.state);
    }

    /// Cancels an open composition when Escape arrives.
    ///
    /// Escape is not one of the keys the key sink claims in the test phase, so
    /// this only runs once the host has already decided to keep the key for
    /// itself. A cancelled composition is still the right answer for it,
    /// because the word is not committed until a boundary key arrives.
    fn escape_answer(
        &self,
        context: &ITfContext,
        vk: u32,
        keyboard: &crate::key::KeyboardState,
    ) -> Option<BOOL> {
        if vk != VK_ESCAPE.0 as u32 || keyboard.ctrl || keyboard.alt || keyboard.win {
            return None;
        }
        let (id, tid, candidate, composition) = {
            let mut state = lock(&self.state);
            if !state.active || !avro_profile_is_active(&state) {
                return None;
            }
            let id = context_id(context);
            let tid = state.tid;
            let context_state = state.contexts.get_mut(&id)?;
            (
                id,
                tid,
                context_state.session.clone(),
                context_state.composition_units,
            )
        };
        if composition == 0 {
            return None;
        }
        let mut candidate = candidate;
        candidate.reset();
        let session: ITfEditSession = EditSession {
            state: self.state.clone(),
            context: Apartment(context.clone()),
            plan: end_plan(),
        }
        .into();
        if request_edit(context, tid, &session).is_err() {
            return Some(FALSE);
        }
        let mut state = lock(&self.state);
        if let Some(context_state) = state.contexts.get_mut(&id) {
            context_state.session = candidate;
            context_state.pending_punctuation = None;
            context_state.suggestion = None;
            context_state.suggestion_moved = false;
            context_state.previewed = None;
        }
        state.candidates.hide();
        Some(TRUE)
    }

    /// Handles one key of a fixed layout while inline composition is enabled.
    ///
    /// The word being typed lives in a TSF composition, so the host draws the
    /// preedit and the candidate card anchors to its range. The engine still
    /// decides every replacement; the shapes it emits drive [`plan`], exactly
    /// like the phonetic path. The first word key starts the composition,
    /// following keys update it, Backspace erases inside it, Space and
    /// punctuation finish it, and a chosen candidate replaces it in one edit.
    ///
    /// Answers whether the key was consumed. The document edits happen through
    /// short synchronous TSF edit sessions before that answer is returned.
    #[allow(clippy::too_many_arguments)]
    fn fixed_inline_key(
        &self,
        context: &ITfContext,
        id: usize,
        tid: u32,
        mut session: Session,
        composition: u32,
        vk: u32,
        scan: u32,
        bytes: &[u8; 256],
        keyboard: KeyboardState,
        modifiers: u32,
        auto_commit_on_space: bool,
    ) -> Result<BOOL> {
        let list_shown = self.list_shown(id);
        let plain = !keyboard.ctrl && !keyboard.alt && !keyboard.win;

        // The open candidate card owns its navigation and its commit keys while
        // it is on screen, exactly as it does for the phonetic engine.
        if list_shown && plain {
            if vk == VK_UP.0 as u32 {
                self.move_in_list(context, id, tid, -1);
                return Ok(TRUE);
            }
            if vk == VK_DOWN.0 as u32 {
                self.move_in_list(context, id, tid, 1);
                return Ok(TRUE);
            }
            if vk == VK_NEXT.0 as u32 || vk == VK_PRIOR.0 as u32 {
                let delta = if vk == VK_NEXT.0 as u32 { 1 } else { -1 };
                if let Some(index) = lock(&self.state).candidates.page(delta) {
                    self.select_row(context, id, tid, index);
                }
                return Ok(TRUE);
            }
            if vk == VK_RETURN.0 as u32 && self.commit_candidate(context, id, tid) {
                // Enter still sends the message or starts the next line. The
                // candidate commit ended the composition synchronously, and the
                // key is replayed once the host has processed that end.
                arm_replay(&self.state, vk, keyboard);
                return Ok(TRUE);
            }
            if vk == VK_SPACE.0 as u32
                && auto_commit_on_space
                && self.highlighted_space_word(id).is_some()
            {
                return Ok(BOOL::from(
                    self.commit_candidate_row(context, id, tid, None, " "),
                ));
            }
            if let Some(slot) = crate::key::candidate_index(vk, keyboard) {
                let row = lock(&self.state).candidates.global_for_slot(slot);
                if let Some(row) = row
                    && self.commit_candidate_row(context, id, tid, Some(row), "")
                {
                    return Ok(TRUE);
                }
            }
        }

        if composition > 0 {
            // Navigation, Tab, Enter and plain-Ctrl shortcuts finish the word
            // before the host sees them. The test phase already committed the
            // ones it claimed and replays them after the composition ends.
            if let Some(boundary) = key::composition_boundary(vk, keyboard) {
                match boundary {
                    key::CompositionBoundary::CommitAndPass => {
                        commit_fixed_composition(
                            &self.state,
                            context,
                            id,
                            tid,
                            session,
                            vk,
                            keyboard,
                        );
                        return Ok(TRUE);
                    }
                    key::CompositionBoundary::Cancel => {
                        cancel_composition(&self.state, context, id, tid, session, composition);
                        return Ok(TRUE);
                    }
                }
            }
            if vk == VK_SPACE.0 as u32 {
                match fixed_tsf::space_action(auto_commit_on_space, composition) {
                    fixed_tsf::SpaceAction::Commit(plan) => {
                        if !request_plan(&self.state, context, tid, plan) {
                            lock(&self.state).reset_context(id);
                            return Ok(TRUE);
                        }
                        session.reset();
                        store_context_session(&self.state, id, session, None);
                        clear_candidates(&self.state);
                        return Ok(TRUE);
                    }
                    fixed_tsf::SpaceAction::EndAndPass => {
                        commit_fixed_composition(
                            &self.state,
                            context,
                            id,
                            tid,
                            session,
                            vk,
                            keyboard,
                        );
                        return Ok(TRUE);
                    }
                }
            }
            if vk == VK_BACK.0 as u32 {
                // The engine removes the last grapheme cluster of its word and
                // reports the units to erase inside the composition. When the
                // word becomes empty, the Update action ends the composition.
                let edit = session.key(key::event(vk, None, keyboard, Phase::Down));
                let plan = match fixed_tsf::word_plan(&edit, composition) {
                    Ok(plan) => plan,
                    Err(_) => {
                        lock(&self.state).reset_context(id);
                        return Ok(TRUE);
                    }
                };
                if !request_plan(&self.state, context, tid, plan) {
                    lock(&self.state).reset_context(id);
                    return Ok(TRUE);
                }
                store_context_session(&self.state, id, session, None);
                self.refresh_candidates(context, id, tid);
                return Ok(TRUE);
            }
            if vk == VK_ESCAPE.0 as u32 {
                // `escape_answer` normally finalizes Escape before this branch;
                // keep the composition from leaking if the host called OnKeyDown
                // on its own.
                session.reset();
                if request_plan(&self.state, context, tid, fixed_tsf::end_plan()) {
                    store_context_session(&self.state, id, session, None);
                } else {
                    lock(&self.state).reset_context(id);
                }
                clear_candidates(&self.state);
                return Ok(TRUE);
            }
            if fixed_boundary_key(vk, keyboard) || is_plain_ctrl_chord(keyboard) {
                // A caret key or an unclaimed Ctrl shortcut ends the word and
                // belongs to the host. Ending the composition synchronously
                // leaves the host its caret before it processes the key.
                session.reset();
                if request_plan(&self.state, context, tid, fixed_tsf::end_plan()) {
                    store_context_session(&self.state, id, session, None);
                } else {
                    lock(&self.state).reset_context(id);
                }
                clear_candidates(&self.state);
                return Ok(FALSE);
            }
            if is_modifier_key(vk) || is_unassigned_key(vk) {
                return Ok(FALSE);
            }
            if !shortcut_allowed(vk, modifiers) {
                return Ok(FALSE);
            }
            let symbol_key = key::is_symbol_key(vk, keyboard);
            let mut character = produced(vk, scan, bytes);
            if symbol_key && character.is_none() {
                character = key::fallback_character(vk, keyboard);
            }
            if is_dead_key_position(vk, keyboard) && character.is_none() {
                if symbol_key {
                    // A dead punctuation key has no character to append; end the
                    // composition and consume the key rather than leak it raw.
                    session.reset();
                    if request_plan(&self.state, context, tid, fixed_tsf::end_plan()) {
                        store_context_session(&self.state, id, session, None);
                    } else {
                        lock(&self.state).reset_context(id);
                    }
                    clear_candidates(&self.state);
                    return Ok(TRUE);
                }
                return Ok(FALSE);
            }
            let event = key::event(vk, character, keyboard, Phase::Down);
            let edit = session.key(event);
            let symbol_text = if edit.insert.is_empty() {
                character.map(|ch| ch.to_string())
            } else {
                Some(edit.insert.clone())
            };
            // A fixed layout can map a punctuation key to a Bengali kar (Probhat
            // brackets type `ে`/`ো`) or to ASCII punctuation. Only output that
            // belongs to a Bengali word extends the composition; everything else
            // finalizes the word and is appended in the same edit.
            let punctuation =
                symbol_key && !symbol_text.as_deref().is_some_and(fixed_tsf::is_word_text);
            if punctuation {
                let text = symbol_text.unwrap_or_default();
                let plan = fixed_tsf::punctuation_plan(&text, composition);
                if !request_plan(&self.state, context, tid, plan) {
                    lock(&self.state).reset_context(id);
                    return Ok(TRUE);
                }
                // The engine may have appended the punctuation to its word
                // buffer; the fixed word is over, so forget it for the next one.
                session.reset();
                store_context_session(&self.state, id, session, None);
                clear_candidates(&self.state);
                return Ok(TRUE);
            }
            let plan = match fixed_tsf::word_plan(&edit, composition) {
                Ok(plan) => plan,
                Err(_) => {
                    lock(&self.state).reset_context(id);
                    return Ok(TRUE);
                }
            };
            let pass_to_host = plan.pass_to_host;
            if !request_plan(&self.state, context, tid, plan) {
                lock(&self.state).reset_context(id);
                return Ok(TRUE);
            }
            store_context_session(&self.state, id, session, None);
            self.refresh_candidates(context, id, tid);
            return Ok(BOOL::from(!pass_to_host));
        }

        // No composition is open: only a key that starts a Bengali word is ours.
        // Space, Enter, Backspace, Escape, caret keys and plain Ctrl shortcuts
        // still belong to the host.
        if is_plain_ctrl_chord(keyboard) {
            if !is_modifier_key(vk) && !is_unassigned_key(vk) {
                self.dismiss_fixed_for_key(id, vk, keyboard);
            }
            return Ok(FALSE);
        }
        if is_modifier_key(vk) || is_unassigned_key(vk) {
            return Ok(FALSE);
        }
        if vk == VK_SPACE.0 as u32
            || vk == VK_RETURN.0 as u32
            || vk == VK_BACK.0 as u32
            || vk == VK_ESCAPE.0 as u32
            || fixed_boundary_key(vk, keyboard)
        {
            self.dismiss_fixed_for_key(id, vk, keyboard);
            return Ok(FALSE);
        }
        if !shortcut_allowed(vk, modifiers) {
            return Ok(FALSE);
        }
        let symbol_key = key::is_symbol_key(vk, keyboard);
        let mut character = produced(vk, scan, bytes);
        if symbol_key && character.is_none() {
            character = key::fallback_character(vk, keyboard);
        }
        if is_dead_key_position(vk, keyboard) && character.is_none() {
            if symbol_key {
                return Ok(TRUE);
            }
            return Ok(FALSE);
        }
        let event = key::event(vk, character, keyboard, Phase::Down);
        let edit = session.key(event);
        let text = if edit.insert.is_empty() {
            character.map(|ch| ch.to_string())
        } else {
            Some(edit.insert.clone())
        };
        let punctuation = symbol_key && !text.as_deref().is_some_and(fixed_tsf::is_word_text);
        if punctuation {
            // Standalone punctuation outside a word is not part of a
            // composition: write it in a short transient range so Word keeps
            // the Bengali run's font slot, and forget the engine's word buffer.
            let text = text.unwrap_or_default();
            session.reset();
            store_context_session(&self.state, id, session, None);
            self.clear_candidates();
            if !text.is_empty() {
                if is_neutral_ascii_symbol(&text) {
                    if !send_unicode_text(&text) {
                        let _ = request_plan(&self.state, context, tid, transient_plan(text));
                    }
                } else {
                    let _ = request_plan(&self.state, context, tid, transient_plan(text));
                }
            }
            return Ok(TRUE);
        }
        if edit.is_noop() {
            let pass_to_host = !edit.swallow;
            store_context_session(&self.state, id, session, None);
            return Ok(BOOL::from(!pass_to_host));
        }
        let plan = match fixed_tsf::word_plan(&edit, 0) {
            Ok(plan) => plan,
            Err(_) => {
                lock(&self.state).reset_context(id);
                return Ok(TRUE);
            }
        };
        if plan.composition == CompositionAction::None && plan.erase == 0 && plan.insert.is_empty()
        {
            store_context_session(&self.state, id, session, None);
            return Ok(BOOL::from(!plan.pass_to_host));
        }
        let pass_to_host = plan.pass_to_host;
        if !request_plan(&self.state, context, tid, plan) {
            lock(&self.state).reset_context(id);
            return Ok(TRUE);
        }
        store_context_session(&self.state, id, session, None);
        self.refresh_candidates(context, id, tid);
        Ok(BOOL::from(!pass_to_host))
    }

    /// Rebuilds the list after an edit and keeps the popup under the caret.
    ///
    /// The anchor is probed before the state lock is taken: the probe is an
    /// edit session and the host may hand control back to this thread.
    fn refresh_candidates(&self, context: &ITfContext, id: usize, tid: u32) {
        let (suggestion, previous, previous_moved, composition) = {
            let state = lock(&self.state);
            let context = state.contexts.get(&id);
            let tables = state.store.tables();
            let prediction = state.store.fixed_tsf_options().enable_word_prediction;
            let suggestion = context.and_then(|context| {
                // Fixed layouts offer real-time word prediction only while the
                // user keeps that option on; the phonetic engine is unaffected.
                if !context.session.is_phonetic() && !prediction {
                    return None;
                }
                // The phonetic engine keeps its list in the composition. A fixed
                // layout has no composition: its typed Bengali word lives in
                // the engine buffer, so the list is built while that is non-empty.
                if context.composition_units == 0
                    && (context.session.is_phonetic()
                        || context
                            .session
                            .fixed_word()
                            .is_none_or(|word| word.is_empty()))
                {
                    return None;
                }
                context.session.suggestion(&SuggestionOptions {
                    // Several pages: the popup shows one page of six and the
                    // arrow keys scroll, so the list has to be longer than a
                    // page for there to be anything beyond it.
                    limit: 40,
                    include_emoji: true,
                    // The raw keys are offered as the second row so a user who
                    // meant English can pick exactly what they typed (R-D40).
                    // A fixed layout ignores this: its first row is the typed
                    // Bengali word.
                    include_english: true,
                    autocorrect: Some(tables.autocorrect()),
                    picks: Some(tables.picks()),
                    ..SuggestionOptions::default()
                })
            });
            let previous = context.and_then(|context| context.suggestion.clone());
            let previous_moved = context.is_some_and(|context| context.suggestion_moved);
            let composition = context.and_then(|context| {
                context
                    .composition
                    .as_ref()
                    .map(|composition| composition.0.clone())
            });
            (suggestion, previous, previous_moved, composition)
        };
        let Some(mut suggestion) =
            suggestion.filter(|suggestion| suggestion.candidates().len() > 1)
        else {
            self.clear_candidates();
            return;
        };
        // The arrow keys moved inside the list the user is looking at. A refresh
        // that rebuilt the same list keeps that row; only a different list, which
        // means the typed word changed, starts again from the first candidate.
        let mut moved = false;
        if let Some(previous) = previous {
            let same = previous.candidates().len() == suggestion.candidates().len()
                && previous
                    .candidates()
                    .iter()
                    .zip(suggestion.candidates())
                    .all(|(old, new)| old.text() == new.text());
            if same {
                suggestion.select(previous.selected());
                moved = previous_moved;
            }
        }
        // The anchor is probed before the state lock: the probe is an edit
        // session and the host may hand control back to this thread. A host
        // can refuse the probe while it is busy; that says nothing about the
        // list, so the card keeps the anchor it already has instead of
        // vanishing. Only a popup with no anchor at all is dropped.
        let anchor = {
            let probed = candidates::probe_anchor(context, tid, composition.as_ref());
            match probed {
                Some(anchor) => Some(anchor),
                None => lock(&self.state).candidates.anchor(),
            }
        };
        let Some(anchor) = anchor else {
            self.clear_candidates();
            return;
        };
        let items: Vec<String> = suggestion
            .candidates()
            .iter()
            .map(|candidate| candidate.text().to_owned())
            .collect();
        let selected = suggestion.selected();
        let mut state = lock(&self.state);
        // Taken with the state lock held: the store has its own lock and this
        // is a read of memory, so no file is touched on the typing path.
        let theme = state.store.theme_preference();
        if let Some(context) = state.contexts.get_mut(&id) {
            context.suggestion = Some(suggestion);
            context.suggestion_moved = moved;
        }
        state.candidates.show(candidates::ShowRequest {
            service: &self.state,
            id,
            items: &items,
            active: selected,
            anchor,
            context,
            tid,
            theme,
        });
    }
}

impl ITfKeyEventSink_Impl for EventSink_Impl {
    fn OnSetFocus(&self, foreground: BOOL) -> Result<()> {
        if !foreground.as_bool() || is_windows_desktop_focused() {
            self.abandon();
        } else {
            self.reload_config_if_changed();
        }
        Ok(())
    }

    fn OnTestKeyDown(
        &self,
        context: Ref<'_, ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        if is_windows_desktop_focused() {
            return Ok(FALSE);
        }
        if self.pass_through_without_ui() {
            return Ok(FALSE);
        }
        let Some((_, keyboard)) = read_keyboard() else {
            return Ok(FALSE);
        };
        let vk = wparam.0 as u32;
        if vk == VK_BACK.0 as u32 && take_one(&INJECTED_BACKSPACES) {
            INJECTED_PASS_PENDING.store(true, AtomicOrdering::SeqCst);
            return Ok(FALSE);
        }
        INJECTED_PASS_PENDING.store(false, AtomicOrdering::SeqCst);
        if vk == VK_RETURN.0 as u32 && take_one(&INJECTED_RETURNS) {
            INJECTED_RETURN_PASS.store(true, AtomicOrdering::SeqCst);
            return Ok(FALSE);
        }
        INJECTED_RETURN_PASS.store(false, AtomicOrdering::SeqCst);
        if let Some(answer) = replay_answer(&self.state, vk) {
            return Ok(answer);
        }
        self.reload_config_if_changed();
        let Some(context) = context.cloned() else {
            return Ok(FALSE);
        };

        let (id, tid, candidate, composition, fixed_tsf) = {
            let state = lock(&self.state);
            if !state.active
                || !avro_profile_is_active(&state)
                || !state.bangla_mode
                || state.ipc_writer.is_none()
            {
                return Ok(FALSE);
            }
            let id = context_id(&context);
            let Some(context_state) = state.contexts.get(&id) else {
                // The first key event can arrive before OnKeyDown has created
                // the context state. There is no composition to boundary yet,
                // so only a key that starts a word is ours.
                return Ok(BOOL::from(key::claims_key(vk, keyboard, false, false)));
            };
            (
                id,
                state.tid,
                context_state.session.clone(),
                context_state.composition_units,
                state.store.fixed_tsf_options(),
            )
        };
        let fixed_inline =
            fixed_tsf.inline_active(candidate.mode() == avro_core::OutputMode::Unicode);

        if !candidate.is_phonetic() {
            // While a fixed-layout composition is open the test phase follows
            // the composition contract: boundaries are claimed and committed
            // here (or cancelled in OnKeyDown), Space/Backspace are ours, and
            // navigation keys stay with the host.
            if fixed_inline && composition > 0 {
                if let Some(boundary) = key::composition_boundary(vk, keyboard) {
                    match boundary {
                        key::CompositionBoundary::CommitAndPass => {
                            commit_fixed_composition(
                                &self.state,
                                &context,
                                id,
                                tid,
                                candidate,
                                vk,
                                keyboard,
                            );
                            return Ok(TRUE);
                        }
                        key::CompositionBoundary::Cancel => return Ok(TRUE),
                    }
                }
                if is_modifier_key(vk) || is_unassigned_key(vk) {
                    return Ok(FALSE);
                }
                let list_shown = self.list_shown(id);
                let plain = !keyboard.ctrl && !keyboard.alt && !keyboard.win;
                if list_shown
                    && plain
                    && matches!(
                        vk,
                        v if v == VK_UP.0 as u32
                            || v == VK_DOWN.0 as u32
                            || v == VK_NEXT.0 as u32
                            || v == VK_PRIOR.0 as u32
                            || v == VK_RETURN.0 as u32
                    )
                {
                    return Ok(TRUE);
                }
                if vk == VK_SPACE.0 as u32 || vk == VK_BACK.0 as u32 {
                    // Space finalizes the word and Backspace erases inside it;
                    // both are handled by the down phase.
                    return Ok(TRUE);
                }
                if vk == VK_ESCAPE.0 as u32 || fixed_boundary_key(vk, keyboard) {
                    // Escape is finalized by `escape_answer` in OnKeyDown; a
                    // caret key or Tab-with-modifier ends the word there and
                    // still belongs to the host.
                    return Ok(FALSE);
                }
                if is_plain_ctrl_chord(keyboard) {
                    // Plain Ctrl shortcuts other than the ones
                    // `composition_boundary` names finish the word in OnKeyDown
                    // and still reach the application.
                    return Ok(FALSE);
                }
                let modifiers =
                    modifier_bits(keyboard.shift, keyboard.ctrl, keyboard.alt, keyboard.win);
                return Ok(BOOL::from(fixed_test_claims_key(vk, modifiers, keyboard)));
            }
            if is_modifier_key(vk) || is_unassigned_key(vk) {
                return Ok(FALSE);
            }
            // A plain Ctrl chord (Ctrl held, Alt NOT held -- AltGr is Ctrl+Alt)
            // is a Windows/application shortcut: Ctrl+A/C/V/X/Z, Ctrl+Backspace
            // and the rest belong to the host. Never route one to layout
            // conversion or character composition, and never claim it, or TSF
            // eats the key with no edit behind it. Ctrl+Backspace also forgets
            // the fixed word and hides the card so the next key starts fresh;
            // the key itself still reaches the host and deletes natively.
            if is_plain_ctrl_chord(keyboard) {
                self.dismiss_fixed_for_key(id, vk, keyboard);
                return Ok(FALSE);
            }
            let list_shown = self.list_shown(id);
            let plain = !keyboard.ctrl && !keyboard.alt && !keyboard.win;
            // While the card is showing, these keys belong to the candidate
            // list and must be claimed so OnKeyDown can run.
            if list_shown
                && plain
                && matches!(
                    vk,
                    v if v == VK_UP.0 as u32
                        || v == VK_DOWN.0 as u32
                        || v == VK_NEXT.0 as u32
                        || v == VK_PRIOR.0 as u32
                )
            {
                return Ok(TRUE);
            }
            if list_shown && plain && vk == VK_RETURN.0 as u32 {
                return Ok(TRUE);
            }
            if list_shown
                && plain
                && vk == VK_SPACE.0 as u32
                && self.highlighted_space_word(id).is_some()
            {
                return Ok(TRUE);
            }
            if vk == VK_SPACE.0 as u32 {
                // The fixed word is already in the document. Space ends it in
                // memory and the host inserts the space itself.
                self.dismiss_fixed_for_key(id, vk, keyboard);
                return Ok(FALSE);
            }
            if vk == VK_RETURN.0 as u32 {
                self.dismiss_fixed_for_key(id, vk, keyboard);
                return Ok(FALSE);
            }
            if vk == VK_BACK.0 as u32 {
                if candidate.fixed_word().is_none_or(|word| word.is_empty()) {
                    return Ok(FALSE);
                }
                return Ok(TRUE);
            }
            if fixed_boundary_key(vk, keyboard) || vk == VK_ESCAPE.0 as u32 {
                // Caret movement, Tab, Delete, Home/End, Escape and their
                // modified forms belong to the host. End the word and pass
                // them through instead of claiming and dropping them.
                self.dismiss_fixed_for_key(id, vk, keyboard);
                return Ok(FALSE);
            }
            let modifiers =
                modifier_bits(keyboard.shift, keyboard.ctrl, keyboard.alt, keyboard.win);
            let claimed = fixed_test_claims_key(vk, modifiers, keyboard);
            if !claimed {
                self.dismiss_fixed_for_key(id, vk, keyboard);
            }
            return Ok(BOOL::from(claimed));
        }

        // No word in progress and no list: `Enter` sends, `Space` types a space.
        // Claiming either is what swallowed `Enter` in Telegram Desktop (R-D43).
        if !key::claims_key(vk, keyboard, composition > 0, self.list_shown(id)) {
            return Ok(FALSE);
        }

        if composition > 0
            && self.list_shown(id)
            && matches!(
                vk,
                v if v == VK_UP.0 as u32
                    || v == VK_DOWN.0 as u32
                    || v == VK_NEXT.0 as u32
                    || v == VK_PRIOR.0 as u32
                    || v == VK_RETURN.0 as u32
            )
        {
            // The list, not the host, owns these keys while it is open.
            return Ok(TRUE);
        }

        if composition > 0 {
            match key::composition_boundary(vk, keyboard) {
                Some(key::CompositionBoundary::CommitAndPass) => {
                    // Commit in the test phase and take the key. The host
                    // still has its insertion point at the composition start
                    // while this event runs, so the key cannot be passed on
                    // now: it is sent back once the host has processed the
                    // end of the composition.
                    commit_composition(&self.state, &context, id, tid, candidate, vk, keyboard);
                    return Ok(TRUE);
                }
                Some(key::CompositionBoundary::Cancel) => {
                    // Claim cancellation keys. OnKeyDown clears the visible
                    // composition and consumes the key.
                    return Ok(TRUE);
                }
                None => {}
            }
        }

        if vk == VK_BACK.0 as u32 && composition == 0 {
            return Ok(FALSE);
        }

        // The list and the boundaries above have already had their say; what is
        // left is an ordinary word key, which is ours only because it can start
        // one. `claims_key` is the same answer `OnKeyDown` gives, so the two
        // callbacks can never disagree about a key.
        Ok(BOOL::from(key::claims_key(
            vk,
            keyboard,
            composition > 0,
            false,
        )))
    }

    fn OnTestKeyUp(
        &self,
        _context: Ref<'_, ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        if is_windows_desktop_focused() || self.pass_through_without_ui() {
            return Ok(FALSE);
        }
        let Some((_, keyboard)) = read_keyboard() else {
            return Ok(FALSE);
        };
        Ok(BOOL::from(claims_bangla_symbol_up(
            &self.state,
            wparam.0 as u32,
            keyboard,
        )))
    }

    fn OnKeyDown(
        &self,
        context: Ref<'_, ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        if is_windows_desktop_focused() {
            self.abandon();
            return Ok(FALSE);
        }
        if self.pass_through_without_ui() {
            return Ok(FALSE);
        }
        let Some(context) = context.cloned() else {
            return Ok(FALSE);
        };
        let vk = wparam.0 as u32;
        if vk == VK_BACK.0 as u32 {
            if INJECTED_PASS_PENDING.swap(false, AtomicOrdering::SeqCst) {
                return Ok(FALSE);
            }
            if take_one(&INJECTED_BACKSPACES) {
                return Ok(FALSE);
            }
        }
        if vk == VK_RETURN.0 as u32 {
            if INJECTED_RETURN_PASS.swap(false, AtomicOrdering::SeqCst) {
                return Ok(FALSE);
            }
            if take_one(&INJECTED_RETURNS) {
                return Ok(FALSE);
            }
        }
        remember_document_foreground();
        if let Some(answer) = replay_answer(&self.state, vk) {
            return Ok(answer);
        }
        self.reload_config_if_changed();
        let scan = (lparam.0 as u32 >> 16) & 0xff;
        let Some((mut bytes, mut keyboard)) = read_keyboard() else {
            return Ok(FALSE);
        };
        let (is_bangla, ignore_caps_lock) = {
            let state = lock(&self.state);
            (state.bangla_mode, state.store.ignore_caps_lock())
        };
        keyboard = key::mode_state(keyboard, is_bangla, ignore_caps_lock);
        if is_bangla && ignore_caps_lock {
            // Bangla typing with "ignore Caps Lock" uses only Shift for the
            // key layer. Clear Caps Lock and set Shift from the physical key
            // state handed to ToUnicodeEx, so the translated character follows
            // Shift alone.
            let shift = physical_shift_down();
            bytes[VK_CAPITAL.0 as usize] &= !0x01;
            if shift {
                bytes[VK_SHIFT.0 as usize] |= 0x80;
            } else {
                bytes[VK_SHIFT.0 as usize] &= !0x80;
            }
            keyboard.shift = shift;
        }
        let modifiers = modifier_bits(keyboard.shift, keyboard.ctrl, keyboard.alt, keyboard.win);
        // Keep the shortcut outside the IME even if a host calls OnKeyDown
        // without the matching OnTestKeyDown decision.
        if keyboard.ctrl && keyboard.alt && vk == u32::from(b'B') {
            return Ok(FALSE);
        }
        if let Some(answer) = self.escape_answer(&context, vk, &keyboard) {
            return Ok(answer);
        }

        let id = context_id(&context);
        let (mut candidate, mut composition, tid, pending_punctuation, fixed_tsf) = {
            let mut state = lock(&self.state);
            if !state.active
                || !avro_profile_is_active(&state)
                || !state.bangla_mode
                || state.ipc_writer.is_none()
            {
                return Ok(FALSE);
            }
            let tid = state.tid;
            // The settings UI publishes a new config version in shared memory
            // after writing the config file atomically. Seeing a newer version
            // reloads the store once, so every open session picks up new
            // settings on the next keystroke without restarting the host.
            let shared_version = avro_ipc::current_version();
            if avro_ipc::newer_version(shared_version, state.seen_config_version).is_some() {
                state.seen_config_version = shared_version;
                state.config_revision = state.config_revision.wrapping_add(1);
                state.store.reload(store::default_dir());
            }
            let learned = state.store.learned();
            let version = state.config_revision;
            let bangla_mode = state.bangla_mode;
            let target_mode = mode_from_bangla(bangla_mode);
            let output_mode = state.output_mode;
            let engine_dirty = state.engine_dirty;
            let store = Arc::clone(&state.store);
            let context_state = state.contexts.entry(id).or_insert_with(|| ContextState {
                context: Apartment(context.clone()),
                session: new_session(&learned, &store, bangla_mode, output_mode),
                applied_version: version,
                composition: None,
                composition_units: 0,
                composition_text: String::new(),
                composition_prefix: String::new(),
                format_anchor: None,
                pending_punctuation: None,
                edit_advised: false,
                suggestion: None,
                suggestion_moved: false,
                previewed: None,
            });
            if context_state.applied_version != version {
                store.apply_to(&mut context_state.session);
                context_state.applied_version = version;
            }
            if engine_dirty || context_state.applied_version != version {
                apply_engine_state(&mut context_state.session, output_mode);
            }
            context_state.session.set_keyboard_mode(target_mode);
            (
                context_state.session.clone(),
                context_state.composition_units,
                tid,
                context_state.pending_punctuation,
                state.store.fixed_tsf_options(),
            )
        };

        let list_shown = self.list_shown(id);
        if !candidate.is_phonetic() {
            // Inline TSF composition for fixed layouts: the word lives in an
            // `ITfComposition`, the card anchors to it, and the same plans the
            // phonetic path uses start, update, commit and clear the preedit.
            // Disabled (or in ANSI mode) the direct fixed path below still runs.
            if fixed_tsf.inline_active(candidate.mode() == avro_core::OutputMode::Unicode) {
                return self.fixed_inline_key(
                    &context,
                    id,
                    tid,
                    candidate,
                    composition,
                    vk,
                    scan,
                    &bytes,
                    keyboard,
                    modifiers,
                    fixed_tsf.auto_commit_on_space,
                );
            }
            // A plain Ctrl chord is a Windows/application shortcut. Pass it
            // through untouched: never translate it, never inject it, never
            // claim it. Only Ctrl+Backspace forgets the fixed word and card;
            // the host still performs its native delete-word.
            if is_plain_ctrl_chord(keyboard) {
                if !is_modifier_key(vk) && !is_unassigned_key(vk) {
                    self.dismiss_fixed_for_key(id, vk, keyboard);
                }
                return Ok(FALSE);
            }
            // A fixed layout's candidate card is a helper, not a composition:
            // the typed word is already in the document. The arrow keys move
            // the highlight without rewriting the document (the fixed engine
            // still holds the typed word), and Space, Enter, a number or a
            // click commit the chosen row by replacing that word in place.
            if list_shown && !keyboard.ctrl && !keyboard.alt && !keyboard.win {
                if vk == VK_UP.0 as u32 {
                    self.move_in_list(&context, id, tid, -1);
                    return Ok(TRUE);
                }
                if vk == VK_DOWN.0 as u32 {
                    self.move_in_list(&context, id, tid, 1);
                    return Ok(TRUE);
                }
                if vk == VK_NEXT.0 as u32 || vk == VK_PRIOR.0 as u32 {
                    let delta = if vk == VK_NEXT.0 as u32 { 1 } else { -1 };
                    let index = lock(&self.state).candidates.page(delta);
                    if let Some(index) = index {
                        self.select_row(&context, id, tid, index);
                    }
                    return Ok(TRUE);
                }
                if vk == VK_RETURN.0 as u32 && self.commit_candidate(&context, id, tid) {
                    // The replacement is injected before the newline, so the
                    // host must not process this Enter ahead of that queue.
                    let _ = inject_virtual_key(VK_RETURN);
                    return Ok(TRUE);
                }
                if vk == VK_SPACE.0 as u32 && self.highlighted_space_word(id).is_some() {
                    return Ok(BOOL::from(
                        self.commit_candidate_row(&context, id, tid, None, " "),
                    ));
                }
                if let Some(slot) = crate::key::candidate_index(vk, keyboard) {
                    let row = lock(&self.state).candidates.global_for_slot(slot);
                    if let Some(row) = row
                        && self.commit_candidate_row(&context, id, tid, Some(row), "")
                    {
                        return Ok(TRUE);
                    }
                }
            }
            if fixed_boundary_key(vk, keyboard) || vk == VK_ESCAPE.0 as u32 {
                self.dismiss_fixed_for_key(id, vk, keyboard);
                return Ok(FALSE);
            }
            // A fixed layout types straight into the document: its edits are
            // immediate replacements planned without a composition and applied
            // to the selection range (`plan_fixed`). A host that refuses the
            // backward range keeps the key and the engine replay is rolled back
            // by not storing the candidate. State-changing no-ops (a space or
            // Enter that resets the word buffer) are stored before the key is
            // passed on, or the next word would continue the old one.
            if !shortcut_allowed(vk, modifiers) {
                return Ok(FALSE);
            }
            let symbol_key = key::is_symbol_key(vk, keyboard);
            let mut character = produced(vk, scan, &bytes);
            if symbol_key && character.is_none() {
                character = key::fallback_character(vk, keyboard);
            }
            if is_dead_key_position(vk, keyboard) && character.is_none() {
                if symbol_key {
                    // Never let a dead punctuation key reach the host raw.
                    store_context_session(&self.state, id, candidate, None);
                    return Ok(TRUE);
                }
                return Ok(FALSE);
            }
            let event = key::event(vk, character, keyboard, Phase::Down);
            let edit = candidate.key(event);
            let mut plan = plan::plan_fixed(&edit);
            if symbol_key {
                plan.pass_to_host = false;
                let symbol_text = if edit.insert.is_empty() {
                    character.map(|ch| ch.to_string())
                } else {
                    Some(edit.insert.clone())
                };
                if let Some(text) = symbol_text.filter(|text| is_neutral_ascii_symbol(text)) {
                    // Word puts neutral ASCII symbols inserted through SetText
                    // in the Latin run, even with the Bengali language tag.
                    // Apply any fixed-layout erase first, then deliver the
                    // symbol as a key event so Word keeps it in the complex run.
                    if edit.erase > 0 && !plan.pass_to_host {
                        plan.insert.clear();
                        plan.pass_to_host = false;
                        if !inject_fixed_edit(edit.erase, "") {
                            return Ok(TRUE);
                        }
                    }
                    store_context_session(&self.state, id, candidate, None);
                    self.clear_candidates();
                    if !send_unicode_text(&text) {
                        let _ = request_plan(&self.state, &context, tid, transient_plan(text));
                    }
                    return Ok(TRUE);
                }
                if edit.is_noop() {
                    let Some(text) = character.map(|ch| ch.to_string()) else {
                        store_context_session(&self.state, id, candidate, None);
                        return Ok(TRUE);
                    };
                    plan = transient_plan(text);
                }
            }
            let pass_to_host = plan.pass_to_host;
            if edit.is_noop() && !plan.replaces_text() {
                store_context_session(&self.state, id, candidate, None);
                // Space and Enter reset the fixed word buffer, so this hides
                // the card; a word that is still in progress keeps it up to date.
                self.refresh_candidates(&context, id, tid);
                return Ok(BOOL::from(!pass_to_host));
            }
            if plan.erase > 0 && !pass_to_host {
                if !inject_fixed_edit(plan.erase, &plan.insert) {
                    return Ok(TRUE);
                }
                store_context_session(&self.state, id, candidate, None);
                self.refresh_candidates(&context, id, tid);
                return Ok(TRUE);
            }
            if !request_plan(&self.state, &context, tid, plan) {
                return Ok(if symbol_key { TRUE } else { FALSE });
            }
            store_context_session(&self.state, id, candidate, None);
            self.refresh_candidates(&context, id, tid);
            return Ok(BOOL::from(!pass_to_host));
        }
        // The same filter the test phase uses. Without it `OnKeyDown` would run
        // `Enter` or `Space` through the range planner with no composition open,
        // which reset the selection on a word already committed - the space
        // after `আমার` came back as a bare `আমার|` (R-D43).
        if !key::claims_key(vk, keyboard, composition > 0, list_shown) {
            return Ok(FALSE);
        }
        if list_shown {
            if vk == VK_UP.0 as u32 {
                self.move_in_list(&context, id, tid, -1);
                return Ok(TRUE);
            }
            if vk == VK_DOWN.0 as u32 {
                self.move_in_list(&context, id, tid, 1);
                return Ok(TRUE);
            }
            if vk == VK_NEXT.0 as u32 || vk == VK_PRIOR.0 as u32 {
                // PageDown and PageUp flip one page of the card and move the
                // engine's highlight onto the row the new page shows, so a
                // commit still means the row the user is looking at.
                let delta = if vk == VK_NEXT.0 as u32 { 1 } else { -1 };
                let index = lock(&self.state).candidates.page(delta);
                if let Some(index) = index {
                    self.select_row(&context, id, tid, index);
                }
                return Ok(TRUE);
            }
            if vk == VK_RETURN.0 as u32 {
                // Enter chooses the row the list is showing, but it is still
                // the host's key: a chat window has to send the message and
                // an editor has to start the next line. The composition ends
                // inside this callback, so the key is handed back once the
                // host has processed that end, the same way the boundary
                // path does it.
                if !self.commit_candidate(&context, id, tid) {
                    return Ok(FALSE);
                }
                arm_replay(&self.state, vk, keyboard);
                return Ok(TRUE);
            }
            if vk == VK_SPACE.0 as u32 && self.highlighted_space_word(id).is_some() {
                // Space commits the row the user moved to, exactly as a click
                // does: the whole word the composition shows is replaced and
                // the key's own space is written in the same edit. Falling
                // through to the table-word path below measured the erase on
                // the *typed* keys, so a longer row such as `আমহাঁড়ি` left the
                // head of `আমার` in front of it (`আমহআমহাঁড়ি`).
                return Ok(BOOL::from(
                    self.commit_candidate_row(&context, id, tid, None, " "),
                ));
            }
            if let Some(slot) = crate::key::candidate_index(vk, keyboard) {
                // A plain number-row key picks the row carrying that number.
                // The serial numbers restart on every page, so the number names
                // a row the user can see, not the same position in the whole
                // list. The digit is a shortcut only while the list is open; it
                // must not also enter text. A number past the end of the page
                // falls through and is typed normally.
                let row = lock(&self.state).candidates.global_for_slot(slot);
                if let Some(row) = row {
                    if self.commit_candidate_row(&context, id, tid, Some(row), "") {
                        return Ok(TRUE);
                    }
                }
            }
        }

        if let Some(boundary) = key::composition_boundary(vk, keyboard) {
            if composition == 0 {
                return Ok(FALSE);
            }

            match boundary {
                key::CompositionBoundary::CommitAndPass => {
                    // The test callback normally commits the composition and
                    // takes the key, so this branch only runs when the host
                    // called OnKeyDown on its own. Commit here as well, take
                    // the key, and let the sender hand it to the host after
                    // the composition end has been processed.
                    commit_composition(&self.state, &context, id, tid, candidate, vk, keyboard);
                    return Ok(TRUE);
                }
                key::CompositionBoundary::Cancel => {
                    // The visible composition goes away, the engine forgets
                    // the word, and the host never sees the key: Ctrl+Z must
                    // not undo the text before the composition, and
                    // Ctrl+Backspace must not delete it.
                    cancel_composition(&self.state, &context, id, tid, candidate, composition);
                    return Ok(TRUE);
                }
            }
        }

        if !shortcut_allowed(vk, modifiers) {
            return Ok(FALSE);
        }

        // Text already committed to the host belongs to the host. Only an
        // open composition has a TSF range this shell may edit; without one,
        // Backspace (including Ctrl+Backspace) must delete the host's text.
        if vk == VK_BACK.0 as u32 && composition == 0 {
            return Ok(FALSE);
        }

        let symbol_key = key::is_symbol_key(vk, keyboard);
        let mut character = produced(vk, scan, &bytes);
        if symbol_key && character.is_none() {
            character = key::fallback_character(vk, keyboard);
        }
        if is_dead_key_position(vk, keyboard) && character.is_none() {
            if symbol_key {
                // Never pass a punctuation key raw in Bengali mode. Without a
                // character there is nothing to write, so only eat the key.
                return Ok(TRUE);
            }
            // Nothing to compose: keep the accent dead. Letting the
            // application see the key would make its own conversion the
            // first call for that accent, which is where dead keys go
            // missing in editors that do not wait for one.
            return Ok(FALSE);
        }
        let event = key::event(vk, character, keyboard, Phase::Down);
        let starts_pending = key::starts_pending_punctuation(vk, character, keyboard);

        if symbol_key
            && key::ends_phonetic_composition(vk, keyboard)
            && composition > 0
            && pending_punctuation.is_none()
            && starts_pending.is_none()
        {
            let mut sampler = candidate.clone();
            let edit = sampler.key(event);
            let text = if edit.insert.is_empty() {
                character.map(|ch| ch.to_string())
            } else {
                Some(edit.insert)
            };
            if let Some(text) = text.filter(|text| is_neutral_ascii_symbol(text)) {
                if !request_plan(&self.state, &context, tid, end_plan()) {
                    let mut state = lock(&self.state);
                    state.reset_context(id);
                    return Ok(TRUE);
                }
                candidate.finish_word();
                store_context_session(&self.state, id, candidate, None);
                self.clear_candidates();
                if !send_unicode_text(&text) {
                    let _ = request_plan(&self.state, &context, tid, transient_plan(text));
                }
                return Ok(TRUE);
            }
        }

        // A standalone punctuation or symbol outside an active word is a
        // transient insertion, not a composition: SetText writes the
        // character, the edit session stamps the Bengali language property,
        // and the caret collapses to TF_ANCHOR_END so Word keeps the Complex
        // Script font slot. Canonical starts such as `.`, `,` and `:` stay in a
        // real composition so their partner key can still extend the sequence.
        if composition == 0 && symbol_key && starts_pending.is_none() {
            let text = character.map(|ch| {
                let mut sampler = candidate.clone();
                let edit = sampler.key(event);
                if edit.insert.is_empty() {
                    ch.to_string()
                } else {
                    edit.insert
                }
            });
            let Some(text) = text else {
                return Ok(TRUE);
            };
            if is_neutral_ascii_symbol(&text) {
                store_context_session(&self.state, id, candidate, None);
                self.clear_candidates();
                if !send_unicode_text(&text) {
                    let _ = request_plan(&self.state, &context, tid, transient_plan(text));
                }
                return Ok(TRUE);
            }
            if !request_plan(&self.state, &context, tid, transient_plan(text)) {
                return Ok(TRUE);
            }
            store_context_session(&self.state, id, candidate, None);
            self.clear_candidates();
            return Ok(TRUE);
        }

        // A pending punctuation sequence keeps its composition open while it
        // can still grow. The state machine decides whether the key extends
        // the sequence, completes it, or continues an open hasanta conjunct.
        if let Some(pending) = pending_punctuation {
            match key::transition_pending_punctuation(pending, vk, character, keyboard) {
                Some(key::PendingTransition::Extend(next)) => {
                    let edit = candidate.key(event);
                    let mut plan = match plan::plan(&edit, composition) {
                        Ok(plan) => plan,
                        Err(_) => {
                            let mut state = lock(&self.state);
                            state.reset_context(id);
                            return Ok(TRUE);
                        }
                    };
                    plan.pass_to_host = false;
                    if !request_plan(&self.state, &context, tid, plan) {
                        let mut state = lock(&self.state);
                        state.reset_context(id);
                        return Ok(TRUE);
                    }
                    store_context_session(&self.state, id, candidate, Some(next));
                    self.refresh_candidates(&context, id, tid);
                    return Ok(TRUE);
                }
                Some(key::PendingTransition::Complete(next)) => {
                    let edit = candidate.key(event);
                    let mut plan = match plan::plan(&edit, composition) {
                        Ok(plan) => plan,
                        Err(_) => {
                            let mut state = lock(&self.state);
                            state.reset_context(id);
                            return Ok(TRUE);
                        }
                    };
                    if next.is_none() {
                        // Write the final punctuation and end the composition
                        // in one edit session, with the language property set
                        // before EndComposition.
                        plan.composition = CompositionAction::End;
                    }
                    plan.pass_to_host = false;
                    if !request_plan(&self.state, &context, tid, plan) {
                        let mut state = lock(&self.state);
                        state.reset_context(id);
                        return Ok(TRUE);
                    }
                    if next.is_none() {
                        candidate.finish_word();
                    }
                    store_context_session(&self.state, id, candidate, next);
                    self.refresh_candidates(&context, id, tid);
                    return Ok(TRUE);
                }
                Some(key::PendingTransition::Continue) => {
                    let edit = candidate.key(event);
                    let mut plan = match plan::plan(&edit, composition) {
                        Ok(plan) => plan,
                        Err(_) => {
                            let mut state = lock(&self.state);
                            state.reset_context(id);
                            return Ok(TRUE);
                        }
                    };
                    plan.pass_to_host = false;
                    if !request_plan(&self.state, &context, tid, plan) {
                        let mut state = lock(&self.state);
                        state.reset_context(id);
                        return Ok(TRUE);
                    }
                    store_context_session(&self.state, id, candidate, None);
                    self.refresh_candidates(&context, id, tid);
                    return Ok(TRUE);
                }
                None => {}
            }

            if vk == VK_BACK.0 as u32 {
                // The engine removes the last key and the pending state is
                // reconstructed from the key suffix that remains.
                let edit = candidate.key(event);
                let plan = match plan::plan(&edit, composition) {
                    Ok(plan) => plan,
                    Err(_) => {
                        let mut state = lock(&self.state);
                        state.reset_context(id);
                        return Ok(FALSE);
                    }
                };
                if !request_plan(&self.state, &context, tid, plan) {
                    let mut state = lock(&self.state);
                    state.reset_context(id);
                    return Ok(FALSE);
                }
                let pending = candidate
                    .keys()
                    .map(str::to_owned)
                    .as_deref()
                    .and_then(key::pending_from_keys);
                store_context_session(&self.state, id, candidate, pending);
                self.refresh_candidates(&context, id, tid);
                return Ok(TRUE);
            }

            if vk == VK_SPACE.0 as u32 || vk == VK_RETURN.0 as u32 {
                // The engine commits the word including the pending
                // punctuation and forgets the word. Space is inserted by the
                // shell below; Enter continues to the host. The keys here are
                // a punctuation sequence, so no table entry applies.
                let mut edit = candidate.key(event);
                edit.commit = true;
                edit.composing = false;
                let mut plan = match plan::plan(&edit, composition) {
                    Ok(plan) => plan,
                    Err(_) => {
                        let mut state = lock(&self.state);
                        state.reset_context(id);
                        return Ok(FALSE);
                    }
                };
                if vk == VK_SPACE.0 as u32 {
                    plan.insert.push(' ');
                    plan.pass_to_host = false;
                }
                let pass_to_host = plan.pass_to_host;
                if !request_plan(&self.state, &context, tid, plan) {
                    let mut state = lock(&self.state);
                    state.reset_context(id);
                    return Ok(FALSE);
                }
                store_context_session(&self.state, id, candidate, None);
                self.clear_candidates();
                return Ok(BOOL::from(!pass_to_host));
            }

            // Any word key after a pending punctuation sequence starts a fresh
            // Bengali grammar word, but it still belongs to the same visible
            // TSF composition. Keeping punctuation in that composition avoids
            // ending and restarting it in two synchronous edit sessions in one
            // key callback, which Word rejects and which lets its caret fall
            // back to the Latin font. Non-text keys still end the composition.
            if key::starts_word(vk) {
                candidate.finish_word();
            } else {
                if !request_plan(&self.state, &context, tid, end_plan()) {
                    let mut state = lock(&self.state);
                    state.reset_context(id);
                    return Ok(FALSE);
                }
                candidate.finish_word();
                store_context_session(&self.state, id, candidate.clone(), None);
                self.clear_candidates();
                composition = 0;
            }
        }

        // Space and Enter finish the word. Both are read before the engine
        // clears it: the row the user moved to names the word to write and the
        // shown word says how many units of the composition it occupies. The
        // shown word is the one on screen - the row an arrow previewed when one
        // did - and never the typed keys' preview, which after an arrow has a
        // different length.
        //
        // Without a move there is no replacement at all: the composition already
        // shows the first candidate, so the commit is that text plus the space
        // the key types. An autocorrect entry is only committed when the user
        // asked for it (R-D39).
        let (chosen, word_units) = if vk == VK_SPACE.0 as u32 || vk == VK_RETURN.0 as u32 {
            let table = auto_pick_word(table_word(&self.state, &candidate));
            let highlighted = if vk == VK_SPACE.0 as u32 {
                self.highlighted_space_word(id)
            } else {
                None
            };
            (
                chosen_space_word(table, highlighted),
                displayed_word_units(&self.state, id),
            )
        } else {
            (None, 0)
        };
        let edit = candidate.key(event);
        let ends_punctuation =
            key::ends_phonetic_composition(vk, keyboard) && starts_pending.is_none();

        let mut plan = match plan::plan(&edit, composition) {
            Ok(plan) => plan,
            Err(_) => {
                // The engine and the document disagree about the composition;
                // do not erase text outside it. Start over on the next key.
                let mut state = lock(&self.state);
                state.reset_context(id);
                return Ok(BOOL::from(symbol_key));
            }
        };
        if symbol_key {
            // A claimed symbol never reaches the host raw.
            plan.pass_to_host = false;
        }
        if composition == 0 && starts_pending.is_some() {
            // A canonical punctuation sequence can start its own composition.
            // Include the nearest preceding Bengali run so the neutral-script
            // danda/visarga keeps the Complex Script font slot.
            plan.anchor = true;
        }
        if ends_punctuation && composition > 0 {
            // Keep the punctuation and the commit in one edit session so the
            // committed range carries GUID_PROP_LANGID before EndComposition.
            plan.composition = CompositionAction::End;
            if symbol_key && plan.insert.is_empty() && plan.erase == 0 {
                if let Some(ch) = character {
                    plan.insert.push(ch);
                }
            }
        }
        if let Some(word) = chosen {
            // The word and the key's own space go in one edit: the word the
            // composition shows is replaced in its range and the composition
            // ends, so the host never sees a half-replaced word and never has
            // to type a second space. Only the word's own units go, because
            // the composition can still hold the words typed before it.
            if word_units > 0 && word_units <= composition {
                let space = vk == VK_SPACE.0 as u32;
                let mut insert = rendered(&candidate, &word);
                if space {
                    insert.push(' ');
                }
                if !request_plan(&self.state, &context, tid, commit_plan(word_units, insert)) {
                    let mut state = lock(&self.state);
                    state.reset_context(id);
                    return Ok(FALSE);
                }
                // Space is written here and consumed; Enter still belongs to
                // the host, which inserts its newline after the composition.
                store_context_session(&self.state, id, candidate, starts_pending);
                self.refresh_candidates(&context, id, tid);
                return Ok(BOOL::from(space));
            }
        }
        if vk == VK_SPACE.0 as u32 {
            // Some TSF hosts do not synthesize the space after the key sink
            // returns FALSE. Insert it in the same edit range and consume the
            // key, so the result is identical in every host and never
            // duplicated.
            plan.insert.push(' ');
            plan.pass_to_host = false;
        }
        if plan.composition == CompositionAction::None && plan.erase == 0 && plan.insert.is_empty()
        {
            store_context_session(&self.state, id, candidate, starts_pending);
            return Ok(BOOL::from(!plan.pass_to_host));
        }

        let pass_to_host = plan.pass_to_host;
        if !request_plan(&self.state, &context, tid, plan) {
            let mut state = lock(&self.state);
            state.reset_context(id);
            return Ok(BOOL::from(symbol_key));
        }

        if ends_punctuation {
            // The punctuation is committed together with the composition.
            // The next key starts a new grammar word.
            candidate.finish_word();
        }
        store_context_session(&self.state, id, candidate, starts_pending);
        self.refresh_candidates(&context, id, tid);
        Ok(BOOL::from(!pass_to_host))
    }

    fn OnKeyUp(
        &self,
        _context: Ref<'_, ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        if is_windows_desktop_focused() {
            if self.has_open_composition() {
                self.abandon();
            }
            return Ok(FALSE);
        }
        if self.pass_through_without_ui() {
            return Ok(FALSE);
        }
        let keyboard = match read_keyboard() {
            Some((_, keyboard)) => keyboard,
            None => {
                return Ok(FALSE);
            }
        };
        // A punctuation or symbol key the key-down phase owned stays owned on
        // release too, so no host can turn the release into raw text.
        let answer = claims_bangla_symbol_up(&self.state, wparam.0 as u32, keyboard);
        Ok(BOOL::from(answer))
    }

    fn OnPreservedKey(&self, _context: Ref<'_, ITfContext>, _rguid: *const GUID) -> Result<BOOL> {
        // This service preserves no keys. The required COM callback is a
        // deliberate no-op so Ctrl+Alt+B follows the normal Windows path.
        Ok(FALSE)
    }
}

impl ITfThreadMgrEventSink_Impl for EventSink_Impl {
    fn OnInitDocumentMgr(&self, _document: Ref<'_, ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnUninitDocumentMgr(&self, _document: Ref<'_, ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnSetFocus(
        &self,
        focus: Ref<'_, ITfDocumentMgr>,
        previous: Ref<'_, ITfDocumentMgr>,
    ) -> Result<()> {
        if is_windows_desktop_focused() {
            self.abandon();
            return Ok(());
        }
        // The focus left our document manager if it is now nothing at all or a
        // different one. `NULL` is the case a single-HWND host uses when the
        // user moves from a text box to a widget that owns no input: the Win32
        // window never changes, so this notification is the only warning the
        // service gets, and ignoring it is what left a composition (and its
        // card) orphaned over the next widget in Qt (R-D45).
        let left = match previous.as_ref() {
            Some(previous) => focus
                .as_ref()
                .is_none_or(|focus| focus.as_raw() != previous.as_raw()),
            // A first focus has nothing of ours to finish.
            None => false,
        };
        if left {
            self.abandon();
        }
        self.reload_config_if_changed();
        query_ui_state(&self.state);
        Ok(())
    }

    fn OnPushContext(&self, _context: Ref<'_, ITfContext>) -> Result<()> {
        Ok(())
    }

    fn OnPopContext(&self, context: Ref<'_, ITfContext>) -> Result<()> {
        let Some(context) = context.as_ref() else {
            return Ok(());
        };
        let id = context_id(context);
        // A host pops a context when it is done with it. If that context was
        // still composing, the word has to be finished before its state goes
        // away, or a host that ran the edit session afterwards would find no
        // shell to end the composition (R-D45).
        commit_and_dismiss(&Arc::downgrade(&self.state), Some(id));
        let mut state = lock(&self.state);
        state.contexts.remove(&id);
        // Hosts like Word push and pop contexts for their own UI; a pop must
        // not hide the card that belongs to the context still being typed in.
        state.candidates.hide_for(id);
        Ok(())
    }
}

impl ITfThreadFocusSink_Impl for EventSink_Impl {
    fn OnSetThreadFocus(&self) -> Result<()> {
        if is_windows_desktop_focused() {
            self.abandon();
        } else {
            query_ui_state(&self.state);
        }
        Ok(())
    }

    fn OnKillThreadFocus(&self) -> Result<()> {
        self.abandon();
        Ok(())
    }
}

/// Clears the stored composition when the host terminates it.
#[implement(ITfCompositionSink)]
struct CompositionSink {
    state: Arc<Mutex<State>>,
    context_id: usize,
}

impl ITfCompositionSink_Impl for CompositionSink_Impl {
    fn OnCompositionTerminated(
        &self,
        ecwrite: u32,
        composition: Ref<'_, ITfComposition>,
    ) -> Result<()> {
        // `EndComposition` may call this sink synchronously while the edit
        // session still owns the state lock. Waiting for that lock would
        // deadlock the text service. The caller that ends the composition
        // clears the same state itself; an externally terminated composition
        // takes the uncontended lock and is cleared here.
        let Ok(mut state) = self.state.try_lock() else {
            return Ok(());
        };
        if let Some(context) = state.contexts.get_mut(&self.context_id) {
            // A host may end the composition itself. The range it leaves
            // behind is committed text, so the preedit style must go with the
            // composition; the shell's own endings cleared it already.
            if let Some(composition) = composition.as_ref() {
                unmark_composition(&context.context, ecwrite, composition);
            }
            context.composition = None;
            context.composition_units = 0;
            context.composition_text.clear();
            context.composition_prefix.clear();
            context.format_anchor = None;
            context.pending_punctuation = None;
            context.suggestion = None;
            context.suggestion_moved = false;
            context.previewed = None;
            context.session.reset();
        }
        // A host can terminate a composition in a context the popup is not
        // showing, so the card stays when it belongs to another one.
        state.candidates.hide_for(self.context_id);
        Ok(())
    }
}

/// Watches the host's own edits, so a caret that leaves the word finishes it.
///
/// Word commits by itself when the user clicks away, but a single-HWND host
/// like Qt only reports that the text store changed: the composition is still
/// ours and the caret has moved out of it. Comparing the host's selection with
/// the composition's range is what tells the two apart (R-D45).
#[implement(ITfTextEditSink)]
struct EditSink {
    state: Arc<Mutex<State>>,
    context_id: usize,
}

impl ITfTextEditSink_Impl for EditSink_Impl {
    fn OnEndEdit(
        &self,
        context: Ref<'_, ITfContext>,
        ecreadonly: u32,
        record: windows::core::InRef<'_, ITfEditRecord>,
    ) -> Result<()> {
        let Some(context) = context.cloned() else {
            return Ok(());
        };
        // Only a selection change can carry the caret out of the word; our own
        // text edits leave it at the composition's end.
        let selection_changed = record.as_ref().is_some_and(|record| {
            // SAFETY: the record is the notification's own and is live here.
            unsafe { record.GetSelectionStatus() }.is_ok_and(|changed| changed.as_bool())
        });
        if !selection_changed {
            return Ok(());
        }
        // The session that produced this edit may still hold the lock. If it
        // does, this notification is about our own edit and there is nothing to
        // do - waiting for the lock here would deadlock the text service.
        let Ok(state) = self.state.try_lock() else {
            return Ok(());
        };
        let Some(context_state) = state.contexts.get(&self.context_id) else {
            return Ok(());
        };
        let Some(composition) = context_state.composition.as_ref() else {
            return Ok(());
        };
        let outside = selection_outside_composition(&context, ecreadonly, &composition.0);
        drop(state);
        if outside {
            commit_and_dismiss(&Arc::downgrade(&self.state), Some(self.context_id));
        }
        Ok(())
    }
}

/// Whether the host's selection now sits outside `composition`.
///
/// A caret before the composition's start, or an end after its end, means the
/// user moved away from the word: the host no longer shows it as being typed,
/// so the shell must finish it rather than leave an underline behind.
fn selection_outside_composition(
    context: &ITfContext,
    ec: u32,
    composition: &ITfComposition,
) -> bool {
    // SAFETY: the composition belongs to this context and `ec` is the read
    // cookie of the notification that named it.
    let Ok(composed) = (unsafe { composition.GetRange() }) else {
        // A composition whose range cannot be read is one to finish.
        return true;
    };
    let mut selection = [TF_SELECTION::default()];
    let mut fetched = 0u32;
    // SAFETY: one writable slot and a writable count.
    if unsafe { context.GetSelection(ec, 0, &mut selection, &mut fetched) }.is_err() || fetched == 0
    {
        return true;
    }
    // SAFETY: the slot was filled by `GetSelection` and is taken exactly once.
    let caret = unsafe { ManuallyDrop::take(&mut selection[0].range) };
    let Some(caret) = caret else {
        return false;
    };
    // SAFETY: both ranges belong to this context and the cookie is live.
    let before = unsafe { caret.CompareStart(ec, &composed, TF_ANCHOR_START) };
    // SAFETY: as above.
    let after = unsafe { caret.CompareEnd(ec, &composed, TF_ANCHOR_END) };
    match (before, after) {
        (Ok(before), Ok(after)) => caret_outside(before, after),
        // A refused comparison says nothing about the caret, so the word stays.
        _ => false,
    }
}

/// Whether a caret with these two comparisons sits outside the composition.
///
/// `CompareStart` answers negative when the caret starts before the composition
/// and `CompareEnd` positive when it ends after it; either is the user having
/// moved away from the word.
#[must_use]
pub(crate) fn caret_outside(before: i32, after: i32) -> bool {
    before < 0 || after > 0
}

/// Advises the text-edit sink on a context, once.
///
/// The sink is what notices that the host moved its caret out of the word, which
/// a single-HWND application reports no other way. A failure is not fatal: the
/// mouse hook and the focus sinks still cover the common cases.
fn advise_edit_sink(context_state: &mut ContextState, state: &Arc<Mutex<State>>, id: usize) {
    if context_state.edit_advised {
        return;
    }
    let Ok(source) = context_state.context.0.cast::<ITfSource>() else {
        return;
    };
    let sink: ITfTextEditSink = EditSink {
        state: state.clone(),
        context_id: id,
    }
    .into();
    let Ok(unknown) = sink.cast::<windows::core::IUnknown>() else {
        return;
    };
    // SAFETY: the sink implements the interface named by the iid and stays
    // referenced by the context for the cookie's life.
    if unsafe { source.AdviseSink(&ITfTextEditSink::IID, &unknown) }.is_ok() {
        context_state.edit_advised = true;
    }
}

/// Applies one range plan under a TSF edit cookie.
#[implement(ITfEditSession)]
struct EditSession {
    state: Arc<Mutex<State>>,
    context: Apartment<ITfContext>,
    plan: RangePlan,
}

impl ITfEditSession_Impl for EditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        let mut state = lock(&self.state);
        apply_plan(
            &self.state,
            &mut state,
            &self.context,
            context_id(&self.context),
            ec,
            &self.plan,
        )
    }
}

fn request_edit(context: &ITfContext, tid: u32, session: &ITfEditSession) -> Result<HRESULT> {
    let flags = TF_CONTEXT_EDIT_CONTEXT_FLAGS(TF_ES_SYNC.0 | TF_ES_READWRITE.0);
    // SAFETY: the context and the edit session are both live for the call.
    unsafe { context.RequestEditSession(tid, session, flags) }
}

/// Queues one edit session instead of waiting for it.
///
/// `TF_ES_ASYNCDONTCARE` lets the framework pick the next moment the host is
/// ready for a write, which is the only moment some hosts accept one that
/// comes from a window procedure rather than from a key callback.
fn request_edit_queued(
    context: &ITfContext,
    tid: u32,
    session: &ITfEditSession,
) -> Result<HRESULT> {
    let flags = TF_CONTEXT_EDIT_CONTEXT_FLAGS(TF_ES_ASYNCDONTCARE.0 | TF_ES_READWRITE.0);
    // SAFETY: the context and the edit session are both live for the call.
    unsafe { context.RequestEditSession(tid, session, flags) }
}

/// Applies one range plan in a synchronous TSF edit session.
fn request_plan(
    state: &Arc<Mutex<State>>,
    context: &ITfContext,
    tid: u32,
    plan: RangePlan,
) -> bool {
    let session: ITfEditSession = EditSession {
        state: state.clone(),
        context: Apartment(context.clone()),
        plan,
    }
    .into();
    matches!(request_edit(context, tid, &session), Ok(hr) if hr.0 >= 0)
}
/// Applies one range plan in a queued TSF edit session.
///
/// The framework runs it at the host's next opportunity, which is the only
/// way to edit a document while the host is handling a mouse message: Word
/// answers a synchronous request from there with a failure.
fn request_plan_queued(
    state: &Arc<Mutex<State>>,
    context: &ITfContext,
    tid: u32,
    plan: RangePlan,
) -> bool {
    let session: ITfEditSession = EditSession {
        state: state.clone(),
        context: Apartment(context.clone()),
        plan,
    }
    .into();
    matches!(request_edit_queued(context, tid, &session), Ok(hr) if hr.0 >= 0)
}

/// Stores the engine state for one context after a successful edit.
fn store_context_session(
    state: &Arc<Mutex<State>>,
    id: usize,
    session: Session,
    pending_punctuation: Option<key::PendingPunctuation>,
) {
    let mut state = lock(state);
    if let Some(context_state) = state.contexts.get_mut(&id) {
        context_state.session = session;
        context_state.pending_punctuation = pending_punctuation;
        // A typed key rewrote the composition from the engine's own buffer, so
        // the row an arrow previewed is no longer what the document shows.
        context_state.previewed = None;
    }
}

/// Marks an open composition as uncommitted input.
///
/// The host draws the preedit from this value; the atom names the display
/// attribute the service registered at activation. A host that does not draw
/// compositions ignores the value, so a failure here never changes the text.
fn mark_composition(context: &ITfContext, ec: u32, range: &ITfRange, atom: u32) -> Result<()> {
    // SAFETY: the property id is a constant and the cookie is valid inside the
    // edit session that owns this range.
    let property: ITfProperty = unsafe { context.GetProperty(&GUID_PROP_ATTRIBUTE)? };
    let mut value = VARIANT::default();
    // SAFETY: the union member is written together with its type tag.
    unsafe {
        let inner = &mut *value.Anonymous.Anonymous;
        inner.vt = VT_I4;
        inner.Anonymous.lVal = atom as i32;
    }
    // SAFETY: the range belongs to the context and the variant is live.
    unsafe { property.SetValue(ec, range, &value) }
}

/// Whether a punctuation or symbol key release belongs to the active Bengali
/// input mode, matching the key-down decision so the host never sees it raw.
fn claims_bangla_symbol_up(state: &Arc<Mutex<State>>, vk: u32, keyboard: KeyboardState) -> bool {
    // Shift may be released before a shifted digit's own key-up, so a digit
    // stays claimed on release even when the shift bit is already gone.
    let symbol = key::is_symbol_key(vk, keyboard) || matches!(vk, 0x30..=0x39);
    if !symbol || !key::wants_key(vk, keyboard) {
        return false;
    }
    let state = lock(state);
    state.active
        && avro_profile_is_active(&state)
        && state.bangla_mode
        && state.ipc_writer.is_some()
}

/// Tags `range` with the Bengali language id.
///
/// Word and other rich editors choose the Latin or Complex Script font from
/// the language of the text. A range written through `ITfRange::SetText` has no
/// language until the service sets it, so Word falls back to the thread's
/// primary keyboard layout (usually en-US) and a danda or a later word is
/// formatted in the Latin font. Every range this service writes carries the
/// Bengali id so the host keeps the complex script font across the composition
/// and commit boundary.
fn tag_language(context: &ITfContext, ec: u32, range: &ITfRange) {
    let Ok(property) = (unsafe { context.GetProperty(&GUID_PROP_LANGID) }) else {
        return;
    };
    let value = variant_from_langid(LANGID);
    // SAFETY: the range belongs to the context and the cookie is valid inside
    // the edit session that owns this range.
    let _ = unsafe { property.SetValue(ec, range, &value) };
}

/// Tags the composition's text as Bengali and ends the composition.
///
/// The range outlives the composition as committed document text, so it has to
/// carry the Bengali language property before the host turns it into ordinary
/// content.
fn finish_composition(context: &ITfContext, ec: u32, composition: &ITfComposition) {
    // SAFETY: the composition belongs to this context and edit cookie.
    if let Ok(range) = unsafe { composition.GetRange() } {
        tag_language(context, ec, &range);
    }
    unmark_composition(context, ec, composition);
    // SAFETY: the cookie is the edit session's and the composition was started
    // by this shell in this document.
    let _ = unsafe { composition.EndComposition(ec) };
}

/// Removes the preedit style before the composition ends.
///
/// A composition's range outlives the composition as committed text, so
/// leaving the value in place would leave the underline under committed words.
fn unmark_composition(context: &ITfContext, ec: u32, composition: &ITfComposition) {
    if let Ok(property) = unsafe { context.GetProperty(&GUID_PROP_ATTRIBUTE) } {
        // SAFETY: the composition belongs to this context and edit cookie.
        if let Ok(range) = unsafe { composition.GetRange() } {
            // SAFETY: the range belongs to the context and the cookie is valid.
            let _ = unsafe { property.Clear(ec, &range) };
        }
    }
}

/// Ends an open composition while keeping its visible text.
///
/// The engine sees the boundary key first, so its word state follows the same
/// rule as the host is about to apply: a space finalises the word, a caret
/// key drops it, and a Ctrl shortcut forgets it. The TSF edit session then
/// ends the composition and leaves the caret after the text that stays in the
/// document.
///
/// The edit session is synchronous, so the composition is closed before this
/// function returns. The host has not processed the end of the composition
/// yet, though: RichEdit keeps its insertion point at the composition start
/// until it does, so a key handed over in this same cycle would paste, tab or
/// delete in front of the committed word. The key is therefore taken here and
/// sent back once the host is done with this event.
fn commit_composition(
    state: &Arc<Mutex<State>>,
    context: &ITfContext,
    id: usize,
    tid: u32,
    session: Session,
    vk: u32,
    keyboard: KeyboardState,
) -> bool {
    if vk == VK_RETURN.0 as u32 {
        // Enter finishes a word like Space does, so the tables decide its
        // text (R-D36). The plan erases the word the document shows rather
        // than the whole composition, which can still hold the words typed
        // before it.
        // `auto_pick_word` answers nothing while auto-pick is off, so Enter
        // keeps the word the composition shows exactly as Space does (R-D39).
        let table = auto_pick_word(table_word(state, &session));
        if let Some(word) = table {
            let units = displayed_word_units(state, id);
            let insert = rendered(&session, &word);
            if units > 0 && request_plan(state, context, tid, commit_plan(units, insert)) {
                let mut session = session;
                let event = key::event(vk, None, keyboard, Phase::Down);
                let _ = session.key(event);
                store_context_session(state, id, session, None);
                clear_candidates(state);
                arm_replay(state, vk, keyboard);
                return true;
            }
        }
    }
    let mut session = session;
    let event = key::event(vk, None, keyboard, Phase::Down);
    let _ = session.key(event);
    if !request_plan(state, context, tid, end_plan()) {
        let mut state = lock(state);
        state.reset_context(id);
        return false;
    }
    store_context_session(state, id, session, None);
    clear_candidates(state);
    arm_replay(state, vk, keyboard);
    true
}

/// Ends a fixed-layout inline composition at a boundary key and replays the key
/// once the host has processed the end.
///
/// The fixed engine forgets its word at the boundary, while the composition's
/// visible text stays in the document as committed text. The key that asked for
/// the boundary (Enter, Tab, a Ctrl shortcut, ...) still belongs to the host, so
/// it is armed for replay exactly like the phonetic path: the host keeps its
/// insertion point at the composition start until it processes the end, and a
/// key delivered before that would land in front of the committed word.
fn commit_fixed_composition(
    state: &Arc<Mutex<State>>,
    context: &ITfContext,
    id: usize,
    tid: u32,
    mut session: Session,
    vk: u32,
    keyboard: KeyboardState,
) -> bool {
    session.reset();
    if !request_plan(state, context, tid, fixed_tsf::end_plan()) {
        let mut state = lock(state);
        state.reset_context(id);
        return false;
    }
    store_context_session(state, id, session, None);
    clear_candidates(state);
    arm_replay(state, vk, keyboard);
    true
}

/// How long the shell waits before it sends a key back to the host.
///
/// The host finishes the key event that ended the composition first; only then
/// does it move its caret to the end of the committed text. The copy has to
/// arrive after that bookkeeping and still while the user holds the modifiers.
const REPLAY_DELAY: Duration = Duration::from_millis(45);

/// A key that arrives sooner than this after a commit is the original key
/// event, which the shell has to keep; a later one is the copy it sent back.
const REPLAY_SETTLE: Duration = Duration::from_millis(20);

/// A key the shell committed a composition for and now owes the host.
struct Replay {
    vk: u32,
    keyboard: KeyboardState,
    at: Instant,
    /// The window that had the focus when the key was taken.
    window: usize,
}

/// Remembers the key for the background sender.
fn arm_replay(state: &Arc<Mutex<State>>, vk: u32, keyboard: KeyboardState) {
    // SAFETY: the call takes no arguments and cannot fail.
    let window = unsafe { GetForegroundWindow() };
    let at = Instant::now();
    {
        let mut state = lock(state);
        state.replay = Some(Replay {
            vk,
            keyboard,
            at,
            window: window.0 as usize,
        });
    }
    let state = Arc::clone(state);
    std::thread::spawn(move || {
        std::thread::sleep(REPLAY_DELAY);
        let pending = {
            let state = lock(&state);
            match state.replay.as_ref() {
                Some(replay) if replay.vk == vk && replay.at == at && state.active => {
                    Some((replay.keyboard, replay.window))
                }
                _ => None,
            }
        };
        let Some((keyboard, window)) = pending else {
            return;
        };
        // SAFETY: the call takes no arguments and cannot fail.
        let foreground = unsafe { GetForegroundWindow() };
        if foreground.0 as usize != window {
            // The user moved on; the key belongs to the window that asked for
            // it and would otherwise land in the wrong document.
            return;
        }
        send_key(vk, keyboard);
    });
}

/// Answers the key sink for a key that came back from the sender.
///
/// The original event is still arriving right after the commit, so the answer
/// depends on time: the immediate one is kept, the delayed copy is passed to
/// the host and clears the record.
fn replay_answer(state: &Arc<Mutex<State>>, vk: u32) -> Option<BOOL> {
    let mut state = lock(state);
    let replay = state.replay.as_ref()?;
    if replay.vk != vk {
        return None;
    }
    if replay.at.elapsed() < REPLAY_SETTLE {
        return Some(TRUE);
    }
    state.replay = None;
    Some(FALSE)
}

/// Sends one key with the modifiers it was pressed with.
fn send_key(vk: u32, keyboard: KeyboardState) {
    let mut inputs = Vec::with_capacity(6);
    let mut pressed = Vec::new();
    for (modifier, wanted) in [(VK_SHIFT.0, keyboard.shift), (VK_CONTROL.0, keyboard.ctrl)] {
        // A modifier the user has already released is pressed for the duration
        // of the key so the host sees the same shortcut. One that is still
        // held is left alone: pressing it again would unbalance its state.
        // SAFETY: reads one virtual key's state.
        if wanted && unsafe { GetAsyncKeyState(i32::from(modifier)) } >= 0 {
            pressed.push(modifier);
            inputs.push(key_input(modifier, 0));
        }
    }
    inputs.push(key_input(vk as u16, 0));
    inputs.push(key_input(vk as u16, KEYEVENTF_KEYUP.0));
    for modifier in pressed {
        inputs.push(key_input(modifier, KEYEVENTF_KEYUP.0));
    }
    // SAFETY: the slice owns every input and the size is the struct's.
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
}

/// Marks keys this service injects so Avro's own keyboard hook does not treat
/// a replayed keystroke as a fresh global hotkey.
const INJECTED_TAG: usize = 0x4F52_5641;

/// Backspaces queued by a fixed-layout replacement and still to pass the key sink.
static INJECTED_BACKSPACES: AtomicUsize = AtomicUsize::new(0);
static INJECTED_PASS_PENDING: AtomicBool = AtomicBool::new(false);
static INJECTED_RETURNS: AtomicUsize = AtomicUsize::new(0);
static INJECTED_RETURN_PASS: AtomicBool = AtomicBool::new(false);
/// Top-level window that was handling the fixed word before a popup click.
static DOCUMENT_FOREGROUND: AtomicIsize = AtomicIsize::new(0);

fn take_one(counter: &AtomicUsize) -> bool {
    let mut current = counter.load(AtomicOrdering::SeqCst);
    loop {
        if current == 0 {
            return false;
        }
        match counter.compare_exchange(
            current,
            current - 1,
            AtomicOrdering::SeqCst,
            AtomicOrdering::SeqCst,
        ) {
            Ok(_) => return true,
            Err(next) => current = next,
        }
    }
}

fn remember_document_foreground() {
    let foreground = unsafe { GetForegroundWindow() };
    if !foreground.0.is_null() {
        DOCUMENT_FOREGROUND.store(foreground.0 as isize, AtomicOrdering::SeqCst);
    }
}

fn restore_document_foreground() {
    let raw = DOCUMENT_FOREGROUND.load(AtomicOrdering::SeqCst);
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut std::ffi::c_void);
    // SAFETY: the handle was a foreground window observed on this desktop.
    unsafe {
        if GetForegroundWindow() != hwnd {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// Replaces already typed fixed-layout text through the host's own input path.
/// Windows 11 Notepad's TSF range does not shift, so erasing cannot go through
/// a TSF edit session there. The backspaces are tagged and pass the key sink.
fn inject_fixed_edit(erase: u32, insert: &str) -> bool {
    let mut inputs = Vec::new();
    for _ in 0..erase {
        inputs.push(key_input(VK_BACK.0, 0));
        inputs.push(key_input(VK_BACK.0, KEYEVENTF_KEYUP.0));
    }
    for ch in insert.chars() {
        let mut buffer = [0u16; 2];
        for unit in ch.encode_utf16(&mut buffer) {
            inputs.push(unicode_input(*unit, KEYEVENTF_UNICODE.0));
            inputs.push(unicode_input(
                *unit,
                KEYEVENTF_UNICODE.0 | KEYEVENTF_KEYUP.0,
            ));
        }
    }
    if inputs.is_empty() {
        return true;
    }
    restore_document_foreground();
    INJECTED_BACKSPACES.fetch_add(erase as usize, AtomicOrdering::SeqCst);
    // SAFETY: the slice owns every input and the size is the struct's.
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
    if sent == 0 {
        INJECTED_BACKSPACES.fetch_sub(erase as usize, AtomicOrdering::SeqCst);
        return false;
    }
    true
}

fn inject_virtual_key(vk: VIRTUAL_KEY) -> bool {
    restore_document_foreground();
    let inputs = [key_input(vk.0, 0), key_input(vk.0, KEYEVENTF_KEYUP.0)];
    if vk == VK_RETURN {
        INJECTED_RETURNS.fetch_add(1, AtomicOrdering::SeqCst);
    }
    // SAFETY: the array owns both inputs and the size is the struct's.
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent == 0 && vk == VK_RETURN {
        INJECTED_RETURNS.fetch_sub(1, AtomicOrdering::SeqCst);
    }
    sent == 2
}

/// Whether `text` is a neutral ASCII symbol that Word only keeps in the
/// complex-script run when it arrives as a key event.
pub(crate) fn is_neutral_ascii_symbol(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|ch| ch.is_ascii_punctuation())
}

/// Injects Unicode text as synthetic key events and answers whether every
/// event was accepted.
fn send_unicode_text(text: &str) -> bool {
    let mut inputs = Vec::new();
    for ch in text.chars() {
        let mut buffer = [0u16; 2];
        for unit in ch.encode_utf16(&mut buffer) {
            inputs.push(unicode_input(*unit, KEYEVENTF_UNICODE.0));
            inputs.push(unicode_input(
                *unit,
                KEYEVENTF_UNICODE.0 | KEYEVENTF_KEYUP.0,
            ));
        }
    }
    if inputs.is_empty() {
        return false;
    }
    let expected = inputs.len();
    // SAFETY: the slice owns every input and the size is the struct's.
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
    sent == expected
}

fn unicode_input(unit: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: KEYBD_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: INJECTED_TAG,
            },
        },
    }
}

fn key_input(vk: u16, flags: u32) -> INPUT {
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

/// Removes the visible composition and forgets the word in progress.
///
/// The key that asked for the cancellation stays inside the text service: the
/// host must not undo or delete text that the composition has already
/// removed.
fn cancel_composition(
    state: &Arc<Mutex<State>>,
    context: &ITfContext,
    id: usize,
    tid: u32,
    session: Session,
    composition: u32,
) -> bool {
    let mut session = session;
    session.reset();
    if !request_plan(state, context, tid, plan::clear(composition)) {
        let mut state = lock(state);
        state.reset_context(id);
        return false;
    }
    store_context_session(state, id, session, None);
    clear_candidates(state);
    true
}

/// The word the shell's tables give for the keys typed so far.
///
/// The autocorrect table wins over a pick (R-D36). The store is cloned out of
/// the state before it is asked, so the lookup never writes a file under the
/// state lock.
fn table_word(state: &Arc<Mutex<State>>, candidate: &Session) -> Option<String> {
    let keys = candidate.keys().map(str::to_owned)?;
    let store = lock(state).store.clone();
    store.word_for(&keys)
}

/// Whether an autocorrect (or remembered-pick) entry may replace the typed word
/// when Space or Enter finishes it without the user having chosen a row.
///
/// It is **off** (R-D39). An entry is offered in the candidate list — the row
/// right after the word the composition shows — and is committed only when the
/// user asks for it with the arrow keys, the wheel, a click or a number key.
/// Space is the key a typist presses without reading the list, so silently
/// swapping the word under the caret for a table entry would rewrite something
/// the user never chose; the list makes the entry one `Down` away instead.
pub(crate) const AUTOCORRECT_AUTO_PICK: bool = false;

/// The table entry a boundary key is allowed to use.
///
/// Empty while [`AUTOCORRECT_AUTO_PICK`] is off, which is what makes Space
/// commit the word the composition already shows.
#[must_use]
pub(super) fn auto_pick_word(table: Option<String>) -> Option<String> {
    if AUTOCORRECT_AUTO_PICK { table } else { None }
}

/// Chooses the word Space commits.
///
/// An explicit arrow move owns the choice. The table entry only ever arrives
/// through [`auto_pick_word`], so with auto-pick off the answer is the row the
/// user moved to or nothing at all — and "nothing" means "keep what the
/// composition shows", which is the first candidate.
pub(super) fn chosen_space_word(
    table: Option<String>,
    highlighted: Option<String>,
) -> Option<String> {
    highlighted.or(table)
}

/// Drops every candidate list and hides the popup.
fn clear_candidates(state: &Arc<Mutex<State>>) {
    let mut state = lock(state);
    for context in state.contexts.values_mut() {
        context.suggestion = None;
        context.suggestion_moved = false;
        context.previewed = None;
    }
    state.candidates.hide();
}

/// Replaces the word the composition shows with a chosen candidate and ends
/// the composition, in one edit session.
///
/// Keyboard and mouse commits both land here: Space, Enter, a number-row key
/// and a click all replace the same units and end the composition the same
/// way, and only the text they write differs (Space appends the space the key
/// would have typed). Measuring the erase on the word the document shows is
/// what keeps a shorter typed word from leaving its head in front of a longer
/// chosen row.
fn commit_candidate_text(
    state: &Arc<Mutex<State>>,
    id: usize,
    text: String,
    tid: u32,
    context: &ITfContext,
    suffix: &str,
) -> bool {
    let (erase, insert, inject, fixed, open) = {
        let state = lock(state);
        let Some(context_state) = state.contexts.get(&id) else {
            return false;
        };
        let session = context_state.session.clone();
        if !session.is_phonetic() {
            if context_state.composition.is_some() {
                // Inline TSF composition: the typed word is the composition
                // itself, so the chosen row replaces that range and ends the
                // composition in the same edit session. With no inline
                // composition the fixed layout writes straight into the
                // document and the row replaces the rendered engine word.
                let shown = displayed_word(context_state);
                let erase = committed_word_units(shown.as_deref(), context_state.composition_units);
                let mut insert = rendered(&session, &text);
                insert.push_str(suffix);
                (erase, insert, false, true, true)
            } else {
                let Some(prefix) = session.fixed_word().filter(|word| !word.is_empty()) else {
                    return false;
                };
                let erase = units(&rendered(&session, &prefix));
                let mut insert = rendered(&session, &text);
                insert.push_str(suffix);
                (erase, insert, true, true, false)
            }
        } else {
            let shown = displayed_word(context_state);
            let erase = committed_word_units(shown.as_deref(), context_state.composition_units);
            let mut insert = rendered(&session, &text);
            insert.push_str(suffix);
            (
                erase,
                insert,
                false,
                false,
                context_state.composition.is_some(),
            )
        }
    };
    // Without an open composition there is nothing for the row to replace; a
    // plan that still erased would reach into text the user already committed.
    if erase == 0 || (!fixed && !open) {
        return false;
    }
    let applied = if inject {
        inject_fixed_edit(erase, &insert)
    } else {
        // A Bijoy session stores its words as Bijoy bytes, so the chosen row is
        // rendered before it reaches the document, exactly like a preview is.
        let plan = commit_plan(erase, insert);
        request_plan(state, context, tid, plan.clone())
            || request_plan_queued(state, context, tid, plan)
    };
    if !applied {
        let mut state = lock(state);
        state.reset_context(id);
        return false;
    }
    let mut state = lock(state);
    if let Some(context) = state.contexts.get_mut(&id) {
        context.session.reset();
        context.pending_punctuation = None;
        context.suggestion = None;
        context.suggestion_moved = false;
        context.previewed = None;
    }
    state.candidates.hide();
    true
}

/// Commits the row the user clicked in the popup.
///
/// The click is handled on the popup's thread, which is the apartment thread,
/// but inside a window procedure rather than a key callback; the commit tries
/// the synchronous session first and queues it when the host refuses (R-D35).
pub(crate) fn click_candidate(service: &Weak<Mutex<State>>, id: usize, index: usize) {
    let Some(state) = service.upgrade() else {
        return;
    };
    let (text, keys, tid, context) = {
        let mut guard = lock(&state);
        let tid = guard.tid;
        let Some(context_state) = guard.contexts.get_mut(&id) else {
            return;
        };
        let Some(suggestion) = context_state.suggestion.as_mut() else {
            return;
        };
        if index >= suggestion.candidates().len() {
            return;
        }
        suggestion.select(index);
        let text = suggestion.candidates()[index].text().to_owned();
        let keys = context_state.session.keys().map(str::to_owned).or_else(|| {
            context_state
                .session
                .fixed_word()
                .filter(|word| !word.is_empty())
        });
        (text, keys, tid, context_state.context.0.clone())
    };
    if commit_candidate_text(&state, id, text.clone(), tid, &context, "") {
        if let Some(keys) = keys {
            // A click is a choice exactly like a key commit, so it teaches the
            // ranking the same way (R-D36, R-D44).
            let store = {
                let mut guard = lock(&state);
                if let Some(context_state) = guard.contexts.get_mut(&id) {
                    context_state.session.learn_for(&keys, &text);
                }
                guard.store.clone()
            };
            remember_pick(&store, &keys, &text);
        }
    }
}

/// Highlights one row of the list, repaints the popup and previews the row in
/// the composition.
///
/// One function serves both callers: an arrow key and a page flip arrive
/// through a key callback, a wheel notch and a page dot through the popup's
/// window procedure. The two only differ in how they find the context, so the
/// move itself lives here once.
///
/// Answers whether the row moved. A refused write leaves the engine and the
/// host disagreeing, so the word in progress is dropped rather than letting
/// Backspace erase text the user cannot see; that also answers `false`, because
/// the caller has to repaint the card it still shows.
fn select_row_in(
    state: &Arc<Mutex<State>>,
    context: &ITfContext,
    id: usize,
    tid: u32,
    index: usize,
) -> bool {
    let plan = {
        let mut guard = lock(state);
        let plan;
        {
            let Some(context_state) = guard.contexts.get_mut(&id) else {
                return false;
            };
            let Some(suggestion) = context_state.suggestion.as_mut() else {
                return false;
            };
            if index >= suggestion.candidates().len() {
                return false;
            }
            suggestion.select(index);
            let text = suggestion.selected_text().map(str::to_owned);
            context_state.suggestion_moved = true;
            plan = text.and_then(|text| preview_plan(context_state, &text));
        }
        guard.candidates.set_selected(index);
        plan
    };
    let Some((text, plan)) = plan else {
        return true;
    };
    if !request_plan(state, context, tid, plan) {
        lock(state).reset_context(id);
        clear_candidates(state);
        return false;
    }
    // The engine diffs its next keystroke against what the document shows, so
    // it has to know the row replaced the word the keys spelled. The next
    // arrow diffs against the same place, which is why the row is also
    // remembered for the next preview.
    let mut guard = lock(state);
    if let Some(context_state) = guard.contexts.get_mut(&id) {
        context_state.session.adopt_preview(&text);
        context_state.previewed = Some(text);
    }
    true
}

/// Points the engine's list at the row the card shows, without writing to the
/// document.
///
/// A wheel notch or a page dot flips the card from the message pump, and Word
/// refuses an edit session there; a queued one is not right either, because
/// the user has only turned a page, not chosen a word. So only the list moves:
/// the composition keeps the word it shows until Space, Enter or an arrow
/// rewrites it, and every one of those replaces the whole word the document
/// can see rather than a guessed prefix.
pub(crate) fn follow_card_selection(service: &Weak<Mutex<State>>, id: usize, index: usize) {
    let Some(state) = service.upgrade() else {
        return;
    };
    // The wheel hook runs from the message pump. An edit session that is in
    // flight may be pumping the very message the hook is handling, so this
    // never waits for the state: a page that cannot record its row is still a
    // page the card shows, and the next key commits the word on screen.
    let Ok(mut state) = state.try_lock() else {
        return;
    };
    let Some(context) = state.contexts.get_mut(&id) else {
        return;
    };
    let Some(suggestion) = context.suggestion.as_mut() else {
        return;
    };
    if index < suggestion.candidates().len() {
        suggestion.select(index);
        // The row the card shows is the row Space commits, not the plain
        // transliteration.
        context.suggestion_moved = true;
    }
}

/// The UTF-16 buffer used for an empty range replacement.
///
/// An empty Rust slice has the dangling non-null address `0x1`. Passing that
/// address to a host can make it dereference an invalid pointer even when the
/// replacement length is zero. A real NUL-terminated buffer keeps the address
/// valid while `cch = 0` still requests an empty replacement.
pub(crate) fn empty_replacement_buffer() -> [u16; 1] {
    [0]
}

/// Replaces the text in a TSF range.
///
/// Empty replacement text still has to reach the host so the document and the
/// engine agree. It uses the native vtable because the slice wrapper cannot
/// express a valid pointer for an empty UTF-16 replacement.
fn set_range_text(range: &ITfRange, ec: u32, text: &[u16]) -> Result<()> {
    if !text.is_empty() {
        // SAFETY: the range is valid and text owns its UTF-16 buffer for the call.
        return unsafe { range.SetText(ec, 0, text) };
    }

    let empty = empty_replacement_buffer();
    let vtbl = Interface::vtable(range);
    // SAFETY: the vtable slot has the documented ITfRange::SetText signature;
    // `empty` remains alive for the duration of the call and `cch = 0` makes
    // the replacement empty.
    unsafe { (vtbl.SetText)(Interface::as_raw(range), ec, 0, PCWSTR(empty.as_ptr()), 0) }.ok()
}

/// Reads the text covered by a range inside the current edit session.
fn range_text(range: &ITfRange, ec: u32) -> String {
    let mut buffer = [0u16; 128];
    let mut copied = 0u32;
    // SAFETY: the range belongs to this edit session, the buffer is writable
    // and TF_TF_MIRROR is zero.
    unsafe { range.GetText(ec, 0, &mut buffer, &mut copied) }
        .ok()
        .map(|()| {
            let len = (copied as usize).min(buffer.len());
            String::from_utf16_lossy(&buffer[..len])
        })
        .unwrap_or_default()
        .trim_end_matches('\0')
        .to_owned()
}

fn apply_plan(
    state_arc: &Arc<Mutex<State>>,
    state: &mut State,
    context: &ITfContext,
    id: usize,
    ec: u32,
    plan: &RangePlan,
) -> Result<()> {
    let atom = state.display_atom;
    let context_state = state
        .contexts
        .get_mut(&id)
        .ok_or_else(|| Error::from(E_FAIL))?;
    let mut range_after_composition = None;
    let text: Vec<u16> = plan.insert.encode_utf16().collect();
    let open_composition = context_state.composition.is_some();
    let range = if matches!(
        plan.composition,
        CompositionAction::Start | CompositionAction::Transient
    ) {
        // Firefox/Gecko needs the composition to exist before its first text
        // notification. Inserting the text first and then starting a
        // composition over it leaves the first character invisible until the
        // next key refreshes the composition.
        //
        // Query the range as if the text were inserted, start the composition
        // over that range, and only then insert the text into the composition's
        // own range. Query-only mode does not change the document. Passing the
        // actual text also makes the interface return the range that would
        // replace a non-empty host selection.
        let insertion: ITfInsertAtSelection = context.cast()?;
        // SAFETY: the edit cookie is valid inside this edit session. Query-only
        // mode does not modify the document, and the text buffer owns its UTF-16
        // data for the call.
        let anchored_range =
            unsafe { insertion.InsertTextAtSelection(ec, TF_IAS_QUERYONLY, &text)? };
        let mut prefix = String::new();
        if let Some(anchor) = context_state.format_anchor.take() {
            let anchor_units = units(&anchor);
            if anchor_units > 0 {
                let mut shifted = 0i32;
                // SAFETY: the query range belongs to this edit session, the
                // shift is bounded by the short anchor and a null halt
                // condition stops at the document start.
                let shift_result = unsafe {
                    anchored_range.ShiftStart(
                        ec,
                        -(anchor_units as i32),
                        &mut shifted,
                        std::ptr::null(),
                    )
                };
                if shift_result.is_ok() && shifted < 0 {
                    let moved = shifted.unsigned_abs().min(anchor_units) as usize;
                    let actual = range_text(&anchored_range, ec);
                    if !actual.is_empty() {
                        prefix = actual;
                    } else {
                        let units: Vec<u16> = anchor.encode_utf16().collect();
                        let tail = &units[units.len().saturating_sub(moved)..];
                        prefix = String::from_utf16_lossy(tail);
                    }
                }
            }
        }
        // A symbol or space inserted on its own would start a new run and let
        // Word choose the script font again. For a transient insertion (for
        // example a standalone danda, which is not ASCII) walk the query range
        // back to the nearest non-ASCII context so the symbol stays in the
        // same complex-script composition and run. The range is only
        // rewritten with the text it already contains plus the new symbol.
        if (plan.anchor || plan.insert.is_ascii()) && prefix.is_ascii() {
            const ASCII_ANCHOR_LIMIT: usize = 48;
            let mut scan_units = 0usize;
            let mut actual = range_text(&anchored_range, ec);
            loop {
                let has_non_ascii = !actual.is_ascii();
                let continue_left = if has_non_ascii {
                    actual.chars().next().is_some_and(|ch| !ch.is_ascii())
                } else {
                    true
                };
                if !continue_left || scan_units >= ASCII_ANCHOR_LIMIT {
                    break;
                }
                let mut shifted = 0i32;
                // SAFETY: the query range belongs to this edit session; a null
                // halt condition stops at the document start.
                let shifted_left =
                    unsafe { anchored_range.ShiftStart(ec, -1, &mut shifted, std::ptr::null()) };
                if shifted_left.is_err() || shifted >= 0 {
                    break;
                }
                scan_units += shifted.unsigned_abs() as usize;
                actual = range_text(&anchored_range, ec);
                if actual.is_empty() {
                    break;
                }
            }
            prefix = actual;
        }
        let composition_context: ITfContextComposition = context.cast()?;
        let sink: ITfCompositionSink = CompositionSink {
            state: state_arc.clone(),
            context_id: id,
        }
        .into();
        // SAFETY: the range is the insertion range and the sink is live for
        // the duration of the call.
        let composition =
            match unsafe { composition_context.StartComposition(ec, &anchored_range, &sink) } {
                Ok(composition) => composition,
                Err(_) if !prefix.is_empty() => {
                    prefix.clear();
                    // SAFETY: as above; retrying without the anchor keeps the key
                    // inside a composition instead of leaking it to the host.
                    let plain_range =
                        unsafe { insertion.InsertTextAtSelection(ec, TF_IAS_QUERYONLY, &text)? };
                    // SAFETY: as above.
                    unsafe { composition_context.StartComposition(ec, &plain_range, &sink)? }
                }
                Err(error) => return Err(error),
            };
        // Use the composition's range for the first text update. Firefox's
        // text store associates that text with the composition immediately.
        // SAFETY: the composition belongs to this context and edit cookie.
        let composition_range = match unsafe { composition.GetRange() } {
            Ok(range) => range,
            Err(error) => {
                // End the empty composition in this edit session. The
                // query-only insertion did not change the document, so ending
                // the composition keeps the engine and host from retaining
                // different composition states.
                let _ = unsafe { composition.EndComposition(ec) };
                return Err(error);
            }
        };
        let mut composed_text = prefix.clone();
        composed_text.push_str(&plan.insert);
        let composed: Vec<u16> = composed_text.encode_utf16().collect();
        tag_language(context, ec, &composition_range);
        if let Err(error) = set_range_text(&composition_range, ec, &composed) {
            // End the empty composition in this edit session. The query-only
            // insertion did not change the document, so a failed SetText leaves
            // no Bengali text to remove; ending the composition keeps the
            // engine and host from retaining different composition states.
            let _ = unsafe { composition.EndComposition(ec) };
            return Err(error);
        }
        tag_language(context, ec, &composition_range);
        // The caret belongs after the text the composition now holds. The
        // range the query-only insertion returned is the point *before* that
        // text, so the composition's own range is the one the caret has to be
        // collapsed from.
        let caret_range = match unsafe { composition.GetRange() } {
            Ok(range) => range,
            Err(_) => composition_range,
        };
        context_state.composition = Some(Apartment(composition));
        context_state.composition_units = units(&plan.insert);
        context_state.composition_prefix = prefix;
        context_state.composition_text = composed_text;
        // The host's own edits are now interesting: one that moves the caret out
        // of this range ends the word (R-D45). Advised once per context.
        advise_edit_sink(context_state, state_arc, id);
        if plan.composition == CompositionAction::Transient {
            // Finish the short composition in the same edit session. Keeping
            // the independent caret range before EndComposition keeps the
            // insertion point after the symbol.
            let caret = unsafe { caret_range.Clone() }?;
            // SAFETY: the clone is independent of the composition range.
            unsafe { caret.Collapse(ec, TF_ANCHOR_END)? };
            context_state.composition_units = 0;
            context_state.composition_text.clear();
            context_state.composition_prefix.clear();
            if let Some(composition) = context_state.composition.take() {
                finish_composition(context, ec, &composition);
            }
            range_after_composition = Some(unsafe { caret.Clone() }?);
            caret
        } else {
            caret_range
        }
    } else if let Some(composition) = context_state.composition.as_ref() {
        // SAFETY: the composition belongs to this context and edit cookie.
        let range = unsafe { composition.GetRange() }?;
        if matches!(
            plan.composition,
            CompositionAction::Update
                | CompositionAction::Clear
                | CompositionAction::End
                | CompositionAction::Commit
                | CompositionAction::Transient
        ) {
            // Rewrite the whole composition range instead of appending at its
            // end. Word creates a new run with the theme Complex Script font
            // when text is inserted into a collapsed end range, which drops a
            // custom Bengali font on punctuation and on the words typed after
            // it. Replacing the existing range keeps its run formatting.
            let next = if plan.composition == CompositionAction::Clear {
                context_state.composition_prefix.clone()
            } else {
                let mut composed = context_state.composition_text.clone();
                truncate_units(&mut composed, plan.erase);
                composed.push_str(&plan.insert);
                composed
            };
            if next != context_state.composition_text {
                let replacement: Vec<u16> = next.encode_utf16().collect();
                tag_language(context, ec, &range);
                set_range_text(&range, ec, &replacement)?;
                tag_language(context, ec, &range);
                context_state.composition_text = next;
            }
            if matches!(
                plan.composition,
                CompositionAction::Clear
                    | CompositionAction::End
                    | CompositionAction::Commit
                    | CompositionAction::Transient
            ) {
                // Ending a composition may invalidate the range it owns. Keep
                // an independent caret range before that happens.
                let after = unsafe { range.Clone() }?;
                // SAFETY: the clone is independent of the composition range.
                unsafe { after.Collapse(ec, TF_ANCHOR_END)? };
                range_after_composition = Some(after);
            }
        } else if plan.replaces_text() {
            let mut composed = context_state.composition_text.clone();
            truncate_units(&mut composed, plan.erase);
            composed.push_str(&plan.insert);
            context_state.composition_text = composed;
            // SAFETY: the cookie is valid inside this edit session.
            unsafe { range.Collapse(ec, TF_ANCHOR_END)? };
            if plan.erase > 0 {
                let mut shifted = 0i32;
                // SAFETY: the erase count is bounded by the composition length
                // checked by the plan, and a null halt condition stops at the
                // range end.
                unsafe {
                    range.ShiftStart(ec, -(plan.erase as i32), &mut shifted, std::ptr::null())?;
                }
            }
            tag_language(context, ec, &range);
            set_range_text(&range, ec, &text)?;
            tag_language(context, ec, &range);
        }
        range
    } else {
        let range = {
            let mut selection = [TF_SELECTION::default()];
            let mut fetched = 0u32;
            // SAFETY: one selection slot is provided and fetched is writable.
            unsafe { context.GetSelection(ec, 0, &mut selection, &mut fetched)? };
            if fetched == 0 {
                return Err(Error::from(E_FAIL));
            }
            // SAFETY: the slot was filled by GetSelection and is taken once;
            // the array is not used afterwards, so it will not double-drop.
            let range = unsafe { ManuallyDrop::take(&mut selection[0].range) }
                .ok_or_else(|| Error::from(E_FAIL))?;
            // Typing replaces a selected range, then leaves the caret at the
            // end of that replacement. Collapsing to START would insert before
            // text already committed in this context.
            // SAFETY: the cookie is valid inside this edit session.
            unsafe { range.Collapse(ec, TF_ANCHOR_END)? };
            if matches!(
                plan.composition,
                CompositionAction::End | CompositionAction::Commit
            ) {
                // There is no composition to invalidate this range, but the
                // terminal text still needs an independent range after the
                // end action.
                range_after_composition = Some(unsafe { range.Clone() }?);
            }
            range
        };

        if plan.erase > 0 {
            let mut shifted = 0i32;
            // SAFETY: the erase count is bounded by the composition length checked
            // by the plan, and a null halt condition means "stop at the range end".
            unsafe {
                range.ShiftStart(ec, -(plan.erase as i32), &mut shifted, std::ptr::null())?;
            }
        }

        if plan.replaces_text()
            && !matches!(
                plan.composition,
                CompositionAction::End | CompositionAction::Commit
            )
        {
            // A delete-only edit has empty replacement text, but it still has to
            // replace the shifted range. Skipping SetText leaves the visible text
            // in place while the engine and composition length move forward.
            set_range_text(&range, ec, &text)?;
            tag_language(context, ec, &range);
        }
        range
    };

    match plan.composition {
        CompositionAction::Start => {}
        CompositionAction::Transient => {
            if let Some(composition) = context_state.composition.take() {
                finish_composition(context, ec, &composition);
                context_state.composition_units = 0;
                context_state.composition_text.clear();
                context_state.composition_prefix.clear();
            }
        }
        CompositionAction::Clear => {
            // The replacement above erased the tracked composition word. End
            // the now-prefix-only composition and forget its length.
            let prefix = context_state.composition_prefix.clone();
            context_state.composition_units = 0;
            context_state.composition_text.clear();
            context_state.composition_prefix.clear();
            context_state.format_anchor = prefix.chars().last().map(|last| last.to_string());
            if let Some(composition) = context_state.composition.take() {
                finish_composition(context, ec, &composition);
            }
        }
        CompositionAction::Update => {
            let prefix_units = units(&context_state.composition_prefix);
            context_state.composition_units =
                units(&context_state.composition_text).saturating_sub(prefix_units);
            if context_state.composition_units == 0 {
                // The last visible unit was deleted. End the empty composition
                // so the next text key starts a fresh one instead of updating a
                // stale range. Capture the caret before ending it because the
                // composition-owned range may be invalid afterwards.
                let caret = unsafe { range.Clone() }?;
                unsafe { caret.Collapse(ec, TF_ANCHOR_END)? };
                range_after_composition = Some(caret);
                context_state.format_anchor = context_state
                    .composition_prefix
                    .chars()
                    .last()
                    .map(|last| last.to_string());
                context_state.composition_text.clear();
                context_state.composition_prefix.clear();
                if let Some(composition) = context_state.composition.take() {
                    finish_composition(context, ec, &composition);
                }
            }
        }
        CompositionAction::End => {
            let ended_text = context_state.composition_text.clone();
            let boundary_insert = plan.insert.chars().last().is_some_and(|last| {
                last == ' ' || (last.is_ascii() && !last.is_ascii_alphanumeric())
            });
            let anchor = boundary_insert
                .then(|| format_anchor(&ended_text))
                .flatten()
                .or_else(|| {
                    plan.insert
                        .is_empty()
                        .then(|| format_anchor(&ended_text))
                        .flatten()
                });
            if let Some(composition) = context_state.composition.take() {
                finish_composition(context, ec, &composition);
            }
            context_state.composition_units = 0;
            context_state.composition_text.clear();
            context_state.composition_prefix.clear();
            context_state.format_anchor = anchor;
            if !open_composition && !text.is_empty() {
                // No composition owned the text: the host did not synthesize
                // Space after the key sink returned FALSE, or punctuation
                // contributes its own text. Use the independent range captured
                // before the end action.
                let after = range_after_composition
                    .as_ref()
                    .ok_or_else(|| Error::from(E_FAIL))?;
                set_range_text(after, ec, &text)?;
                tag_language(context, ec, after);
            }
        }
        CompositionAction::Commit => {
            // A candidate commit: with an open composition its whole range was
            // rewritten with the chosen word and its trailing space before
            // ending, so the host sees one edit with the run formatting intact.
            let ended_text = context_state.composition_text.clone();
            let boundary_insert = plan.insert.chars().last().is_some_and(|last| {
                last == ' ' || (last.is_ascii() && !last.is_ascii_alphanumeric())
            });
            let anchor = boundary_insert
                .then(|| format_anchor(&ended_text))
                .flatten();
            let mut caret = range_after_composition.take();
            if !open_composition && plan.replaces_text() {
                set_range_text(&range, ec, &text)?;
                tag_language(context, ec, &range);
                let end = unsafe { range.Clone() }?;
                // SAFETY: the clone is this session's own range.
                unsafe { end.Collapse(ec, TF_ANCHOR_END)? };
                caret = Some(end);
            }
            context_state.composition_units = 0;
            context_state.composition_text.clear();
            context_state.composition_prefix.clear();
            context_state.format_anchor = if open_composition { anchor } else { None };
            if let Some(composition) = context_state.composition.take() {
                finish_composition(context, ec, &composition);
            }
            range_after_composition = caret;
        }
        CompositionAction::None => {}
    }

    // A host draws an open composition as preedit from the attribute value on
    // its range. The edit above replaced the text inside that range, so the
    // value is applied again after every update; a composition that ended
    // above is gone, and its committed text keeps no style.
    // The attribute goes on the range the composition owns, exactly as the
    // reference text services do it; no host probes the style beforehand.
    if let Some(composition) = context_state.composition.as_ref() {
        // SAFETY: the composition belongs to this context and edit cookie.
        if let Ok(range) = unsafe { composition.GetRange() } {
            tag_language(context, ec, &range);
            if let Some(atom) = atom {
                let _ = mark_composition(context, ec, &range, atom);
            }
        }
    }

    // Keep the caret after the text just written. The range is cloned because
    // collapsing the range a composition owns would empty the composition.
    // SAFETY: both calls are inside the edit session and operate on a copy.
    let caret = match range_after_composition {
        Some(caret) => caret,
        None => unsafe { range.Clone() }?,
    };
    unsafe { caret.Collapse(ec, TF_ANCHOR_END)? };
    let mut selection = [TF_SELECTION {
        range: ManuallyDrop::new(Some(caret)),
        style: TF_SELECTIONSTYLE {
            ase: TF_AE_NONE,
            ..TF_SELECTIONSTYLE::default()
        },
    }];
    // SAFETY: the selection array owns one range reference.
    let set = unsafe { context.SetSelection(ec, &selection) };
    // SAFETY: the slot was initialized above and is dropped exactly once here.
    unsafe { ManuallyDrop::drop(&mut selection[0].range) };
    set
}

/// The keys that carry an accent on the standard layouts.
pub(crate) fn is_dead_key_position(vk: u32, keyboard: KeyboardState) -> bool {
    if keyboard.ctrl || keyboard.alt || keyboard.win {
        return false;
    }
    matches!(
        vk,
        0xBA // ; :
            | 0xBB // = +
            | 0xBD // - _
            | 0xBF // / ?
            | 0xC0 // ` ~
            | 0xDB // [ {
            | 0xDC // \ |
            | 0xDD // ] }
            | 0xDE // ' "
    )
}

/// Puts a dead accent back into the keyboard state after discarding it.
///
/// `produced` handles a dead key by asking for the space composition and
/// throwing it away, which also clears the accent. Running the dead key once
/// more leaves exactly one accent pending, the state the key was pressed in, so
/// the next key composes with it as it would have without the engine.
fn restore_dead_key(vk: u32, scan: u32, bytes: &[u8; 256]) {
    // SAFETY: zero asks for the layout of the calling thread.
    let layout = unsafe { GetKeyboardLayout(0) };
    let mut buffer = [0u16; 8];
    // SAFETY: the state array is 256 bytes and the buffer is writable.
    let _ = unsafe { ToUnicodeEx(vk, scan, bytes, &mut buffer, 0, Some(layout)) };
}

/// Whether the physical Shift key is down.
///
/// Bangla typing with "ignore Caps Lock" must derive the key layer from Shift
/// alone, never from Caps Lock.
fn physical_shift_down() -> bool {
    // SAFETY: query only; no handles or buffers are touched.
    (unsafe { GetKeyState(VK_SHIFT.0 as i32) } as u16 & 0x8000) != 0
}

fn read_keyboard() -> Option<([u8; 256], KeyboardState)> {
    let mut bytes = [0u8; 256];
    // SAFETY: the array has the documented 256-byte length.
    unsafe { GetKeyboardState(&mut bytes) }.ok()?;
    let state = KeyboardState {
        shift: bytes[VK_SHIFT.0 as usize] & 0x80 != 0,
        ctrl: bytes[VK_CONTROL.0 as usize] & 0x80 != 0,
        alt: bytes[VK_MENU.0 as usize] & 0x80 != 0,
        win: (bytes[VK_LWIN.0 as usize] | bytes[VK_RWIN.0 as usize]) & 0x80 != 0,
        caps_lock: bytes[VK_CAPITAL.0 as usize] & 0x01 != 0,
    };
    Some((bytes, state))
}

fn produced(vk: u32, scan: u32, bytes: &[u8; 256]) -> Option<char> {
    // SAFETY: zero asks for the keyboard layout of the calling thread, which is
    // the thread TSF is delivering the key on.
    let layout = unsafe { GetKeyboardLayout(0) };
    let mut buffer = [0u16; 8];
    // SAFETY: the state array is 256 bytes and the buffer is writable.
    let count = unsafe { ToUnicodeEx(vk, scan, bytes, &mut buffer, 0, Some(layout)) };
    if count < 0 {
        // A dead key put an accent in the keyboard state. The accent is not
        // Bengali text, so ask for its space composition, throw it away, and
        // press the dead key again so the accent is still pending for the key
        // that follows — the keyboard nobody expected the engine to touch.
        let mut flush = [0u16; 8];
        // SAFETY: same buffers, a harmless key.
        let _ = unsafe { ToUnicodeEx(VK_SPACE.0 as u32, scan, bytes, &mut flush, 0, Some(layout)) };
        restore_dead_key(vk, scan, bytes);
        return None;
    }
    if count == 0 {
        return None;
    }
    String::from_utf16_lossy(&buffer[..count as usize])
        .chars()
        .next()
}

#[cfg(test)]
mod neutral_symbol_tests {
    use super::is_neutral_ascii_symbol;

    #[test]
    fn neutral_ascii_symbols_use_typed_key_insertion() {
        for text in ["@", ";", "?", "..."] {
            assert!(is_neutral_ascii_symbol(text), "{text} is a neutral symbol");
        }
        for text in ["", " ", "\t", "a", "0", "।", "আমি@"] {
            assert!(
                !is_neutral_ascii_symbol(text),
                "{text:?} is not a neutral ASCII symbol"
            );
        }
    }
}
