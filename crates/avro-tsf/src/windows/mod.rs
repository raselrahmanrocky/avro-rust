//! The Windows TSF shell: COM wiring around the pure key and range planners.
//!
//! Only this module and the crate-root `profile_filter` module may contain
//! platform code. `key` and `plan` stay free of Windows types so they can be
//! tested on any host.

mod candidates;
mod display;
pub(crate) mod profiles;
mod registration;
mod service;
#[cfg(test)]
mod tests;

use std::ffi::c_void;

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, S_FALSE,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::core::{GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

/// The text service class. Registers as an in-process COM server.
pub(crate) const CLSID: GUID = GUID::from_u128(0x7c0a4b9e_2d61_4f8a_9b3e_5a1d8c7f2e40);
/// The bn-BD language profile inside `CLSID`.
pub(crate) const PROFILE: GUID = GUID::from_u128(0xa3e1d6b2_8c4f_4f0a_b7d2_1e9c6a5f3b21);
/// Bengali (Bangladesh), the only language the profile is registered for.
pub(crate) const LANGID: u16 = 0x0845;
/// `CLSID` in the registry's brace form.
pub(crate) const CLSID_STRING: &str = "{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}";
/// `PROFILE` in the registry's brace form, used by the registration tests.
#[cfg(test)]
pub(crate) const PROFILE_STRING: &str = "{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}";

/// The class factory hand-out for `service::TextService`.
#[implement(IClassFactory)]
struct ClassFactory;

impl IClassFactory_Impl for ClassFactory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<'_, IUnknown>,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if riid.is_null() || ppv.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the caller supplied an out pointer, and the interface is
        // handed over with the reference that QueryInterface adds.
        let unknown: IUnknown = service::TextService::new().into();
        unsafe { unknown.query(riid, ppv) }.ok()
    }

    fn LockServer(&self, _lock: windows::core::BOOL) -> Result<()> {
        Ok(())
    }
}

/// Entry point used by COM to create the class factory.
///
/// # Safety
///
/// COM calls this with a readable class id, a readable interface id and a
/// writable out pointer, as required by the in-process server contract.
#[unsafe(no_mangle)]
pub extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    // SAFETY: all three pointers were checked above.
    let clsid = unsafe { *rclsid };
    if clsid != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = ClassFactory.into();
    // SAFETY: the query contract is the caller's out pointer and interface id.
    unsafe { factory.query(riid, ppv) }
}

/// The shell keeps the DLL loaded: it has no per-process caches to flush, and
/// returning `S_FALSE` avoids unloading a module that TSF may still call into.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

/// Registers the COM class and the bn-BD TSF language profile.
#[unsafe(no_mangle)]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    match registration::register() {
        Ok(()) => HRESULT(0),
        Err(error) => error.code(),
    }
}

/// Removes the language profile and the COM class registration.
#[unsafe(no_mangle)]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    match registration::unregister() {
        Ok(()) => HRESULT(0),
        Err(error) => error.code(),
    }
}
