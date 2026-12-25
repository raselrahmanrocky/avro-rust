//! Prints the TSF profile state as `key=value` lines for the live harness.
//!
//! Read-only helper: it asks the TSF profile manager for the Avro profiles'
//! registered/enabled flags and for this thread's active keyboard profile.
//! Run with:
//!
//! ```text
//! cargo run -p avro-ui --features settings-file --example tsf_state
//! ```

use avro_ui::tsf_lifecycle::{
    AVRO_CLSID, AvroProfile, GUID_ANSI, GUID_FIXED, GUID_PHONETIC, LANGID_BANGLA, LANGID_ENGLISH,
    NATIVE_US_HKL, PROFILE_TYPE_INPUT_PROCESSOR, PROFILE_TYPE_KEYBOARD_LAYOUT, ZERO_GUID,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
    TF_INPUTPROCESSORPROFILE, TF_IPP_FLAG_ENABLED,
};
use windows::core::{GUID, IUnknown};

fn guid_string(guid: GUID) -> String {
    let bytes = guid.data4;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        guid.data1,
        guid.data2,
        guid.data3,
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7]
    )
}

fn identify(profile: &TF_INPUTPROCESSORPROFILE) -> Option<AvroProfile> {
    if profile.dwProfileType != PROFILE_TYPE_INPUT_PROCESSOR
        || !guid_string(profile.clsid).eq_ignore_ascii_case(AVRO_CLSID)
    {
        return None;
    }
    let guid = guid_string(profile.guidProfile);
    AvroProfile::ALL.into_iter().find(|candidate| {
        candidate.langid() == profile.langid
            && match candidate {
                AvroProfile::Phonetic => guid == GUID_PHONETIC,
                AvroProfile::Fixed => guid == GUID_FIXED,
                AvroProfile::Ansi => guid == GUID_ANSI,
            }
    })
}

fn main() {
    // SAFETY: no reserved pointer and a fixed apartment model are allowed.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let owned = hr.0 >= 0;
    let manager: Result<ITfInputProcessorProfileMgr, _> = unsafe {
        CoCreateInstance(
            &CLSID_TF_InputProcessorProfiles,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    };
    let manager = match manager {
        Ok(manager) => manager,
        Err(_) => {
            println!("error=no_manager");
            std::process::exit(2);
        }
    };

    let mut states = [(false, false); 3];
    for langid in [LANGID_BANGLA, LANGID_ENGLISH] {
        let Ok(profiles) = (unsafe { manager.EnumProfiles(langid) }) else {
            continue;
        };
        loop {
            let mut entries = [TF_INPUTPROCESSORPROFILE::default()];
            let mut fetched = 0_u32;
            // SAFETY: `entries` is writable for its whole length and `fetched`
            // is a live out-pointer.
            let result = unsafe { profiles.Next(&mut entries, &raw mut fetched) };
            if result.is_err() || fetched == 0 {
                break;
            }
            let entry = entries[0];
            if let Some(profile) = identify(&entry) {
                states[profile.index()] = (true, entry.dwFlags & TF_IPP_FLAG_ENABLED != 0);
            }
        }
    }
    for profile in AvroProfile::ALL {
        let name = match profile {
            AvroProfile::Phonetic => "Phonetic",
            AvroProfile::Fixed => "Fixed",
            AvroProfile::Ansi => "Ansi",
        };
        let (registered, enabled) = states[profile.index()];
        println!("profile.{name}.registered={}", u8::from(registered));
        println!("profile.{name}.enabled={}", u8::from(enabled));
    }

    let mut profile = TF_INPUTPROCESSORPROFILE::default();
    if unsafe { manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &raw mut profile) }.is_ok() {
        let clsid = guid_string(profile.clsid);
        let guid = guid_string(profile.guidProfile);
        let hkl = profile.hkl.0 as usize;
        let kind = if let Some(avro) = identify(&profile) {
            match avro {
                AvroProfile::Phonetic => "AvroPhonetic",
                AvroProfile::Fixed => "AvroFixed",
                AvroProfile::Ansi => "AvroAnsi",
            }
        } else if profile.dwProfileType == PROFILE_TYPE_KEYBOARD_LAYOUT
            && profile.langid == LANGID_ENGLISH
            && clsid.eq_ignore_ascii_case(ZERO_GUID)
            && guid.eq_ignore_ascii_case(ZERO_GUID)
            && hkl == NATIVE_US_HKL
        {
            "SystemEnglish"
        } else {
            "Other"
        };
        println!("active={kind}");
    }
    if owned {
        // SAFETY: balanced with the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
}
