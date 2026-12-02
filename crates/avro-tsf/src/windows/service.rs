//! The text service, its key sink and the edit session that writes ranges.

use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex, MutexGuard};

use avro_core::dispatch::{self, KeyboardMode};
use avro_core::layout::{Layout, LayoutId};
use avro_core::{Phase, Session};
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::Foundation::{E_FAIL, FALSE, LPARAM, TRUE, WPARAM};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardState, ToUnicodeEx, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_ESCAPE,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::TextServices::{
    GUID_COMPARTMENT_KEYBOARD_DISABLED, GUID_COMPARTMENT_KEYBOARD_OPENCLOSE, ITfCompartmentMgr,
    ITfComposition, ITfCompositionSink, ITfCompositionSink_Impl, ITfContext, ITfContextComposition,
    ITfDocumentMgr, ITfEditSession, ITfEditSession_Impl, ITfKeyEventSink, ITfKeyEventSink_Impl,
    ITfKeystrokeMgr, ITfSource, ITfTextInputProcessor, ITfTextInputProcessor_Impl,
    ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl, ITfThreadFocusSink,
    ITfThreadFocusSink_Impl, ITfThreadMgr, ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl,
    TF_AE_END, TF_ANCHOR_END, TF_ANCHOR_START, TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_ES_READWRITE,
    TF_ES_SYNC, TF_MOD_ALT, TF_MOD_CONTROL, TF_PRESERVEDKEY, TF_SELECTION, TF_SELECTIONSTYLE,
};
use windows::core::{BOOL, Error, GUID, HRESULT, Interface, Ref, Result, implement};

use super::HOTKEY;
use crate::key::{self, KeyboardState};
use crate::plan::{self, CompositionAction, RangePlan};

const PHONETIC_ID: &str = dispatch::PHONETIC_LAYOUT_ID;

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

/// The keys a layout maps to text, which are the keys an IME may claim.
fn printable(vk: u32) -> bool {
    matches!(
        vk,
        0x20 // Space
            | 0x30..=0x39 // Digits
            | 0x41..=0x5A // Letters
            | 0x60..=0x6F // Numpad
            | 0xBA..=0xC0 // OEM punctuation and tilde
            | 0xDB..=0xDE // Brackets, backslash and quotes
            | 0x08 // Backspace
            | 0x0D // Enter
    )
}

/// A VARIANT holding a boolean, the form every shell compartment uses.
fn variant_from_bool(value: bool) -> VARIANT {
    let mut variant = VARIANT::default();
    // SAFETY: the union member is written together with its type tag.
    unsafe {
        let inner = &mut *variant.Anonymous.Anonymous;
        inner.vt = VT_BOOL;
        inner.Anonymous.boolVal = VARIANT_BOOL(if value { -1 } else { 0 });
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
const HOTKEY_DESCRIPTION: &str = "Toggle Bengali";

/// Everything one activation owns. Guarded by a single mutex; the text service,
/// the key sink and the edit sessions all reach it through an shared pointer.
struct State {
    session: Session,
    tid: u32,
    active: bool,
    composition: Option<Apartment<ITfComposition>>,
    /// UTF-16 units the composition currently holds, tracked from the edits we
    /// applied. TSF offers no cheap length query, and this is exact as long as
    /// every composition edit goes through this shell.
    composition_units: u32,
    last_context: Option<Apartment<ITfContext>>,
    /// The thread manager of the apartment the service is active in, kept for
    /// the shell compartments the key sink writes.
    thread_mgr: Option<Apartment<ITfThreadMgr>>,
}

impl State {
    fn reset_typing(&mut self) {
        self.session.reset();
        self.composition = None;
        self.composition_units = 0;
    }
}

fn lock(state: &Arc<Mutex<State>>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn new_session() -> Session {
    let layout = Layout::new(LayoutId::from(PHONETIC_ID), "Avro Phonetic");
    let mut session = Session::new(layout).expect("the phonetic layout is always valid");
    // A text service is an input method: activating it is the user's choice to
    // type Bengali, so it starts on instead of swallowing the first key.
    session.set_keyboard_mode(KeyboardMode::Bangla);
    session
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

const fn preserved_key() -> TF_PRESERVEDKEY {
    TF_PRESERVEDKEY {
        uVKey: b'B' as u32,
        uModifiers: TF_MOD_CONTROL | TF_MOD_ALT,
    }
}

fn end_plan() -> RangePlan {
    RangePlan {
        erase: 0,
        insert: String::new(),
        composition: CompositionAction::End,
        pass_to_host: false,
    }
}

/// The TSF text input processor.
#[implement(ITfTextInputProcessorEx, ITfTextInputProcessor)]
pub(crate) struct TextService {
    state: Arc<Mutex<State>>,
    lifecycle: Mutex<Lifecycle>,
}

impl TextService {
    pub(crate) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                session: new_session(),
                tid: 0,
                active: false,
                composition: None,
                composition_units: 0,
                last_context: None,
                thread_mgr: None,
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
        {
            let mut life = self
                .lifecycle
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if life.active {
                return Ok(());
            }

            let keystroke: ITfKeystrokeMgr = thread_mgr.cast()?;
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

            let key = preserved_key();
            let description: Vec<u16> = HOTKEY_DESCRIPTION.encode_utf16().collect();
            // A hotkey that another IME already owns is not fatal: Bengali
            // typing still works, only the toggle shortcut is unavailable.
            // SAFETY: the constants live for the process lifetime and the
            // description slice outlives the call.
            let _ = unsafe { keystroke.PreserveKey(tid, &HOTKEY, &key, &description) };

            let mut state = lock(&self.state);
            state.active = true;
            state.tid = tid;
            state.thread_mgr = Some(Apartment(thread_mgr.clone()));
            state.session.set_keyboard_mode(KeyboardMode::Bangla);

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
            // SAFETY: these are the objects advised in activate(), still alive.
            unsafe {
                let _ = keystroke.UnadviseKeyEventSink(life.tid);
                let _ = keystroke.UnpreserveKey(&HOTKEY, &preserved_key());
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

        let mut state = lock(&self.state);
        // The document may still hold the composition: tell it to finish
        // rather than leaving a range that no service owns.
        let stale = state
            .last_context
            .clone()
            .map(|context| (context, state.tid));
        if let Some((context, tid)) = stale {
            let session: ITfEditSession = EditSession {
                state: self.state.clone(),
                context: context.clone(),
                plan: end_plan(),
            }
            .into();
            let _ = request_edit(&context, tid, &session);
        }
        state.active = false;
        state.tid = 0;
        state.thread_mgr = None;
        state.reset_typing();
        state.last_context = None;
        Ok(())
    }
}

impl TextService {
    /// Opens the shells' keyboard compartments and marks the IME as on.
    ///
    /// These are the values the framework and the language bar read: without
    /// them the service receives keys but the taskbar keeps claiming that no
    /// IME is running, and Alt+Shift / Ctrl+Space skip the profile.
    fn publish_compartments(
        &self,
        thread_mgr: &ITfThreadMgr,
        tid: u32,
        read_only: bool,
    ) -> Result<()> {
        let manager: ITfCompartmentMgr = thread_mgr.cast()?;
        let open_close = unsafe { manager.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE) }?;
        let disabled = unsafe { manager.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_DISABLED) }?;

        let on = variant_from_bool(true);
        // A secure desktop is told that the ordinary keyboard is disabled, so
        // the framework does not offer the text service there.
        let off = variant_from_bool(read_only);
        // SAFETY: both compartments exist and the values are boolean VARIANTs
        // that stay alive for the calls.
        unsafe {
            open_close.SetValue(tid, &on)?;
            disabled.SetValue(tid, &off)?;
        }
        Ok(())
    }

    /// Closes the compartments before the service goes away.
    fn clear_compartments(&self, thread_mgr: &ITfThreadMgr, tid: u32) {
        let Ok(manager) = thread_mgr.cast::<ITfCompartmentMgr>() else {
            return;
        };
        let Ok(compartment) =
            (unsafe { manager.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE) })
        else {
            return;
        };
        let empty = VARIANT::default();
        // SAFETY: an empty VARIANT clears a compartment that held a boolean.
        unsafe {
            let _ = compartment.SetValue(tid, &empty);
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

/// The object advised for key, thread and focus events.
#[implement(ITfKeyEventSink, ITfThreadMgrEventSink, ITfThreadFocusSink)]
struct EventSink {
    state: Arc<Mutex<State>>,
}

impl EventSink {
    fn new(state: Arc<Mutex<State>>) -> Self {
        Self { state }
    }

    /// Drops the word in progress and ends any composition it left open.
    fn abandon(&self) {
        let (context, tid) = {
            let mut state = lock(&self.state);
            state.session.reset();
            (state.last_context.clone(), state.tid)
        };
        if let Some(context) = context {
            let session: ITfEditSession = EditSession {
                state: self.state.clone(),
                context: context.clone(),
                plan: end_plan(),
            }
            .into();
            let _ = request_edit(&context, tid, &session);
        }
        let mut state = lock(&self.state);
        state.composition = None;
        state.composition_units = 0;
        state.last_context = None;
    }

    /// Records whether the IME is on, the value the language bar shows.
    fn publish_open_close(&self, opened: bool) {
        let thread_mgr = lock(&self.state).thread_mgr.clone();
        let Some(thread_mgr) = thread_mgr else {
            return;
        };
        let Ok(manager) = thread_mgr.0.cast::<ITfCompartmentMgr>() else {
            return;
        };
        let Ok(compartment) =
            (unsafe { manager.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE) })
        else {
            return;
        };
        let value = variant_from_bool(opened);
        let tid = lock(&self.state).tid;
        // SAFETY: the compartment exists and the value lives for the call.
        unsafe {
            let _ = compartment.SetValue(tid, &value);
        }
    }
}

impl ITfKeyEventSink_Impl for EventSink_Impl {
    fn OnSetFocus(&self, foreground: BOOL) -> Result<()> {
        if !foreground.as_bool() {
            self.abandon();
        }
        Ok(())
    }

    fn OnTestKeyDown(
        &self,
        _context: Ref<'_, ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        let state = lock(&self.state);
        if !state.active || !state.session.keyboard_mode().is_bangla() {
            return Ok(FALSE);
        }
        drop(state);
        let Some((_, keyboard)) = read_keyboard() else {
            return Ok(FALSE);
        };
        Ok(BOOL::from(key::wants_key(wparam.0 as u32, keyboard)))
    }

    fn OnTestKeyUp(
        &self,
        _context: Ref<'_, ITfContext>,
        _wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        Ok(FALSE)
    }

    fn OnKeyDown(
        &self,
        context: Ref<'_, ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<BOOL> {
        let Some(context) = context.cloned() else {
            return Ok(FALSE);
        };
        let vk = wparam.0 as u32;
        let scan = (lparam.0 as u32 >> 16) & 0xff;
        let Some((bytes, keyboard)) = read_keyboard() else {
            return Ok(FALSE);
        };
        let modifiers = modifier_bits(keyboard.shift, keyboard.ctrl, keyboard.alt, keyboard.win);

        let (edit, composition, tid) = {
            let mut state = lock(&self.state);
            if !state.active || !state.session.keyboard_mode().is_bangla() {
                return Ok(FALSE);
            }
            state.last_context = Some(Apartment(context.clone()));
            let (composition, tid) = (state.composition_units, state.tid);
            if !shortcut_allowed(vk, modifiers) {
                return Ok(FALSE);
            }

            // Ctrl+Backspace removes the word in progress as a whole, the way
            // the other IMEs on this machine behave. Typing it into an empty
            // engine removes nothing, so outside a composition the key returns
            // to the application and deletes the previous word as usual.
            if modifiers & 0x0002 != 0 && vk == VK_BACK.0 as u32 && composition > 0 {
                state.reset_typing();
                drop(state);
                let session: ITfEditSession = EditSession {
                    state: self.state.clone(),
                    context: Apartment(context.clone()),
                    plan: end_plan(),
                }
                .into();
                let _ = request_edit(&context, tid, &session);
                return Ok(TRUE);
            }

            if modifiers & 0x0002 == 0 && vk == VK_ESCAPE.0 as u32 && composition > 0 {
                state.reset_typing();
                drop(state);
                let session: ITfEditSession = EditSession {
                    state: self.state.clone(),
                    context: Apartment(context.clone()),
                    plan: end_plan(),
                }
                .into();
                let _ = request_edit(&context, tid, &session);
                return Ok(TRUE);
            }

            let character = produced(vk, scan, &bytes);
            if is_dead_key_position(vk, keyboard) && character.is_none() {
                // Nothing to compose: keep the accent dead. Letting the
                // application see the key would make its own conversion the
                // first call for that accent, which is where dead keys go
                // missing in editors that do not wait for one.
                return Ok(FALSE);
            }
            let event = key::event(vk, character, keyboard, Phase::Down);
            let edit = state.session.key(event);
            (edit, composition, tid)
        };

        let plan = match plan::plan(&edit, composition) {
            Ok(plan) => plan,
            Err(_) => {
                // The engine and the document disagree about the composition;
                // do not erase text outside it. Start over on the next key.
                let mut state = lock(&self.state);
                state.reset_typing();
                return Ok(FALSE);
            }
        };

        if plan.composition == CompositionAction::None && plan.erase == 0 && plan.insert.is_empty()
        {
            return Ok(BOOL::from(!plan.pass_to_host));
        }

        let session: ITfEditSession = EditSession {
            state: self.state.clone(),
            context: Apartment(context.clone()),
            plan: plan.clone(),
        }
        .into();
        match request_edit(&context, tid, &session) {
            Ok(hr) if hr.0 >= 0 => Ok(BOOL::from(!plan.pass_to_host)),
            _ => {
                let mut state = lock(&self.state);
                state.reset_typing();
                Ok(FALSE)
            }
        }
    }

    fn OnKeyUp(
        &self,
        _context: Ref<'_, ITfContext>,
        _wparam: WPARAM,
        _lparam: LPARAM,
    ) -> Result<BOOL> {
        Ok(FALSE)
    }

    fn OnPreservedKey(&self, context: Ref<'_, ITfContext>, rguid: *const GUID) -> Result<BOOL> {
        if rguid.is_null() {
            return Ok(FALSE);
        }
        // SAFETY: the caller guarantees a readable GUID pointer.
        if unsafe { *rguid } != HOTKEY {
            return Ok(FALSE);
        }
        let Some(context) = context.cloned() else {
            let opened = {
                let mut state = lock(&self.state);
                state.session.toggle_keyboard_mode();
                state.reset_typing();
                state.session.keyboard_mode().is_bangla()
            };
            self.publish_open_close(opened);
            return Ok(TRUE);
        };
        let (tid, opened) = {
            let mut state = lock(&self.state);
            state.session.toggle_keyboard_mode();
            state.session.reset();
            (state.tid, state.session.keyboard_mode().is_bangla())
        };
        // The language bar and the taskbar read this value, so the toggle is
        // invisible to them unless it is written here as well.
        self.publish_open_close(opened);
        let session: ITfEditSession = EditSession {
            state: self.state.clone(),
            context: Apartment(context.clone()),
            plan: end_plan(),
        }
        .into();
        // Ending a composition that is not there is a harmless no-op. The
        // toggle must succeed even if the current document refuses edits.
        let _ = request_edit(&context, tid, &session);
        Ok(TRUE)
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
        let changed = previous.as_ref().is_some_and(|previous| {
            focus
                .as_ref()
                .is_none_or(|focus| focus.as_raw() != previous.as_raw())
        });
        if changed {
            self.abandon();
        }
        Ok(())
    }

    fn OnPushContext(&self, _context: Ref<'_, ITfContext>) -> Result<()> {
        Ok(())
    }

    fn OnPopContext(&self, _context: Ref<'_, ITfContext>) -> Result<()> {
        Ok(())
    }
}

impl ITfThreadFocusSink_Impl for EventSink_Impl {
    fn OnSetThreadFocus(&self) -> Result<()> {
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
}

impl ITfCompositionSink_Impl for CompositionSink_Impl {
    fn OnCompositionTerminated(
        &self,
        _ecwrite: u32,
        _composition: Ref<'_, ITfComposition>,
    ) -> Result<()> {
        let mut state = lock(&self.state);
        state.composition = None;
        state.composition_units = 0;
        state.session.reset();
        Ok(())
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
        apply_plan(&self.state, &mut state, &self.context, ec, &self.plan)
    }
}

fn request_edit(context: &ITfContext, tid: u32, session: &ITfEditSession) -> Result<HRESULT> {
    let flags = TF_CONTEXT_EDIT_CONTEXT_FLAGS(TF_ES_SYNC.0 | TF_ES_READWRITE.0);
    // SAFETY: the context and the edit session are both live for the call.
    unsafe { context.RequestEditSession(tid, session, flags) }
}

fn apply_plan(
    state_arc: &Arc<Mutex<State>>,
    state: &mut State,
    context: &ITfContext,
    ec: u32,
    plan: &RangePlan,
) -> Result<()> {
    let range = match state.composition.as_ref() {
        Some(composition) => {
            // SAFETY: the composition belongs to this context and edit cookie.
            let range = unsafe { composition.GetRange() }?;
            // SAFETY: the cookie is valid inside this edit session.
            unsafe { range.Collapse(ec, TF_ANCHOR_END)? };
            range
        }
        None => {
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
            // SAFETY: the cookie is valid inside this edit session.
            unsafe { range.Collapse(ec, TF_ANCHOR_START)? };
            range
        }
    };

    if plan.erase > 0 {
        let mut shifted = 0i32;
        // SAFETY: the erase count is bounded by the composition length checked
        // by the plan, and a null halt condition means "stop at the range end".
        unsafe {
            range.ShiftStart(ec, -(plan.erase as i32), &mut shifted, std::ptr::null())?;
        }
    }

    let text: Vec<u16> = plan.insert.encode_utf16().collect();
    // SAFETY: the range is valid and text owns its UTF-16 buffer for the call.
    unsafe { range.SetText(ec, 0, &text)? };

    match plan.composition {
        CompositionAction::Start => {
            let composition_context: ITfContextComposition = context.cast()?;
            let sink: ITfCompositionSink = CompositionSink {
                state: state_arc.clone(),
            }
            .into();
            // SAFETY: the range holds the text to compose and the sink is live.
            let composition = unsafe { composition_context.StartComposition(ec, &range, &sink)? };
            state.composition = Some(Apartment(composition));
            state.composition_units = u32::try_from(text.len()).unwrap_or(u32::MAX);
        }
        CompositionAction::Update => {
            state.composition_units = state
                .composition_units
                .saturating_sub(plan.erase)
                .saturating_add(u32::try_from(text.len()).unwrap_or(u32::MAX));
        }
        CompositionAction::End => {
            if let Some(composition) = state.composition.take() {
                // SAFETY: the cookie is the edit session's and the composition
                // was started by this shell in this document.
                let _ = unsafe { composition.EndComposition(ec) };
            }
            state.composition_units = 0;
        }
        CompositionAction::None => {}
    }

    // Keep the caret after the text just written. The range is cloned because
    // collapsing the range a composition owns would empty the composition.
    // SAFETY: both calls are inside the edit session and operate on a copy.
    let caret = unsafe { range.Clone() }?;
    unsafe { caret.Collapse(ec, TF_ANCHOR_END)? };
    let mut selection = [TF_SELECTION {
        range: ManuallyDrop::new(Some(caret)),
        style: TF_SELECTIONSTYLE {
            ase: TF_AE_END,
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
