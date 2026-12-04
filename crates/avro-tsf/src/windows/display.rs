//! The display attribute that marks a composition as uncommitted input.
//!
//! A host draws a composition with a style of its own when it implements
//! composition rendering; the style the text framework ends up using is the
//! one named by the `GUID_PROP_ATTRIBUTE` value the service puts on the
//! composition range. The shell registers one attribute: `TF_ATTR_INPUT`, a
//! dotted underline under the text. That is the preedit look BornoTSF and the
//! Windows input methods show, and it is what separates the word still being
//! typed from text that has already been committed.
//!
//! The glyphs keep the colour, font and size the document gave them; only the
//! line names a colour of its own, so the underline is visible on a light page
//! and the word itself is never restyled.
//!
//! The attribute GUID names the object the host asks for through
//! `ITfDisplayAttributeProvider`; the object itself carries the style. Both
//! live in this module so a host never has to guess where the style comes from.

use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL};
use windows::Win32::UI::TextServices::{
    IEnumTfDisplayAttributeInfo, IEnumTfDisplayAttributeInfo_Impl, ITfDisplayAttributeInfo,
    ITfDisplayAttributeInfo_Impl, TF_ATTR_INPUT, TF_CT_NONE, TF_DA_COLOR, TF_DA_COLOR_0,
    TF_DISPLAYATTRIBUTE, TF_LS_DOT,
};
use windows::core::{BOOL, BSTR, GUID, Result, implement};

/// The attribute the shell puts on an open composition.
///
/// The value is arbitrary as long as it is unique; the shell registers it with
/// the category manager, which hands back the atom hosts read.
pub(crate) const ATTRIBUTE: GUID = GUID::from_u128(0x6d3e2a91_7c54_4b1e_9d2f_8a0c5b7e4f31);

/// Shown in the text-framework's own diagnostics.
const DESCRIPTION: &str = "Avro Bengali composition";

/// A colour the attribute leaves to the host, so the glyphs keep the document's
/// own colour, no background is painted behind the word and the line follows
/// the text colour.
fn unset() -> TF_DA_COLOR {
    TF_DA_COLOR {
        r#type: TF_CT_NONE,
        Anonymous: TF_DA_COLOR_0 { nIndex: 0 },
    }
}

/// The style an open composition carries: text unchanged, dotted line under it.
fn attribute() -> TF_DISPLAYATTRIBUTE {
    TF_DISPLAYATTRIBUTE {
        crText: unset(),
        crBk: unset(),
        lsStyle: TF_LS_DOT,
        fBoldLine: BOOL(0),
        crLine: unset(),
        bAttr: TF_ATTR_INPUT,
    }
}

/// The attribute object a host receives from the provider.
#[implement(ITfDisplayAttributeInfo)]
pub(crate) struct AttributeInfo;

impl ITfDisplayAttributeInfo_Impl for AttributeInfo_Impl {
    fn GetGUID(&self) -> Result<GUID> {
        Ok(ATTRIBUTE)
    }

    fn GetDescription(&self) -> Result<BSTR> {
        Ok(BSTR::from(DESCRIPTION))
    }

    fn GetAttributeInfo(&self, info: *mut TF_DISPLAYATTRIBUTE) -> Result<()> {
        if info.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: the caller supplied a writable structure, as the interface
        // contract requires.
        unsafe { info.write(attribute()) };
        Ok(())
    }

    fn SetAttributeInfo(&self, _info: *const TF_DISPLAYATTRIBUTE) -> Result<()> {
        // The style is part of the product; a host cannot restyle it.
        Err(E_NOTIMPL.into())
    }

    fn Reset(&self) -> Result<()> {
        Ok(())
    }
}

/// The one-element enumerator the provider hands out.
#[implement(IEnumTfDisplayAttributeInfo)]
pub(crate) struct AttributeEnumerator {
    /// How many entries were handed out; there is exactly one to hand out.
    position: AtomicU32,
}

impl AttributeEnumerator {
    pub(crate) fn new() -> Self {
        Self {
            position: AtomicU32::new(0),
        }
    }

    fn position(&self) -> u32 {
        self.position.load(Ordering::Relaxed)
    }
}

impl IEnumTfDisplayAttributeInfo_Impl for AttributeEnumerator_Impl {
    fn Clone(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        let clone = AttributeEnumerator::new();
        clone.position.store(self.position(), Ordering::Relaxed);
        Ok(clone.into())
    }

    fn Next(
        &self,
        count: u32,
        infos: *mut Option<ITfDisplayAttributeInfo>,
        fetched: *mut u32,
    ) -> Result<()> {
        if infos.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let start = self.position();
        let available = u32::from(start == 0);
        let returned = count.min(available);
        for index in 0..returned {
            // SAFETY: the caller supplied room for `count` entries and
            // `returned` never exceeds it.
            unsafe { infos.add(index as usize).write(Some(AttributeInfo.into())) };
        }
        if !fetched.is_null() {
            // SAFETY: the caller supplied a writable count, as the contract
            // requires.
            unsafe { fetched.write(returned) };
        }
        self.position
            .store(start.saturating_add(returned), Ordering::Relaxed);
        Ok(())
    }

    fn Reset(&self) -> Result<()> {
        self.position.store(0, Ordering::Relaxed);
        Ok(())
    }

    fn Skip(&self, count: u32) -> Result<()> {
        let end = self.position().saturating_add(count);
        self.position.store(end, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_composition_is_marked_as_input() {
        let attribute = attribute();
        assert_eq!(attribute.bAttr, TF_ATTR_INPUT);
        assert_eq!(attribute.lsStyle, TF_LS_DOT);
        assert_eq!(attribute.crText.r#type.0, TF_CT_NONE.0);
        assert_eq!(attribute.crBk.r#type.0, TF_CT_NONE.0);
        assert_eq!(attribute.crLine.r#type.0, TF_CT_NONE.0);
        assert_eq!(attribute.fBoldLine.0, 0);
    }

    /// Hands out one attribute, then nothing, and reports the same GUID the
    /// service registers with the category manager.
    #[test]
    fn the_enumerator_hands_out_the_attribute_once() {
        let enumerator: IEnumTfDisplayAttributeInfo = AttributeEnumerator::new().into();
        let mut slot = [None];
        let mut fetched = 0u32;
        // SAFETY: the slice has room for the single entry that was asked for.
        unsafe { enumerator.Next(&mut slot, &mut fetched) }.unwrap();
        assert_eq!(fetched, 1);
        let info = slot[0].take().expect("one attribute");
        // SAFETY: the interface is live and the structure is writable.
        let guid = unsafe { info.GetGUID() }.unwrap();
        assert_eq!(guid, ATTRIBUTE);
        let mut style = attribute();
        // SAFETY: the interface is live and the structure is writable.
        unsafe { info.GetAttributeInfo(&mut style) }.unwrap();
        assert_eq!(style.lsStyle, TF_LS_DOT);

        let mut none = 0u32;
        let mut empty = [None];
        // SAFETY: the slice is writable and the enumerator has nothing left.
        unsafe { enumerator.Next(&mut empty, &mut none) }.unwrap();
        assert_eq!(none, 0);

        // SAFETY: the enumerator is live.
        unsafe { enumerator.Reset() }.unwrap();
        // SAFETY: the slice is writable after the reset.
        unsafe { enumerator.Next(&mut slot, &mut fetched) }.unwrap();
        assert_eq!(fetched, 1);
    }

    /// A clone continues where the original stopped.
    #[test]
    fn a_clone_keeps_the_position() {
        let enumerator: IEnumTfDisplayAttributeInfo = AttributeEnumerator::new().into();
        let mut slot = [None];
        let mut fetched = 0u32;
        // SAFETY: the slice has room for the single entry that was asked for.
        unsafe { enumerator.Next(&mut slot, &mut fetched) }.unwrap();
        // SAFETY: the enumerator is live.
        let clone = unsafe { enumerator.Clone() }.unwrap();
        let mut none = 0u32;
        let mut empty = [None];
        // SAFETY: the slice is writable and the clone starts past the entry.
        unsafe { clone.Next(&mut empty, &mut none) }.unwrap();
        assert_eq!(none, 0);
    }
}
