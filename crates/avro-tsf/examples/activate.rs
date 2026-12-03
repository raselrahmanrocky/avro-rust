//! Checks what the text framework knows about this install.
//!
//! `cargo run -p avro-tsf --example activate [-- <clsid> <profile>]`
//!
//! The check reads the profile back through the same interfaces the installer
//! uses, then asks TSF to activate it. `ActivateProfile` needs the input
//! processor profile type and permission to switch away from the current
//! input language; with those parameters it can change the session's active
//! input method from a console process.

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::UI::TextServices::{
        CLSID_TF_InputProcessorProfiles, CLSID_TF_ThreadMgr, ITfInputProcessorProfileMgr,
        ITfInputProcessorProfiles, ITfThreadMgr, ITfThreadMgrEx, TF_INPUTPROCESSORPROFILE,
        TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE, TF_IPPMF_FORSESSION, TF_PROFILETYPE_INPUTPROCESSOR,
    };
    use windows::core::{GUID, Interface};

    // The keyboard category, the only one the profile query accepts.
    const KEYBOARD: GUID = GUID::from_u128(0x34745c63_b2f0_4784_8b67_5e12c8701a31);
    let language = 0x0845u16;
    let mut clsid = GUID::from_u128(0x7c0a4b9e_2d61_4f8a_9b3e_5a1d8c7f2e40);
    let mut profile = GUID::from_u128(0xa3e1d6b2_8c4f_4f0a_b7d2_1e9c6a5f3b21);
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let query_only = arguments.first().map(String::as_str) == Some("--query-only");
    let profile_arguments = if query_only {
        &arguments[1..]
    } else {
        &arguments
    };
    if profile_arguments.len() == 2 {
        clsid = parse_guid(&profile_arguments[0])?;
        profile = parse_guid(&profile_arguments[1])?;
    }

    // SAFETY: the apartment is entered for the process and every call below
    // returns its own error.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let thread: ITfThreadMgr =
            CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
        let extended: ITfThreadMgrEx = thread.cast()?;
        let mut client = 0u32;
        extended.ActivateEx(&mut client, 0)?;
        println!("thread manager active, client {client}");

        let profiles: ITfInputProcessorProfiles =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
        let manager: ITfInputProcessorProfileMgr = profiles.cast()?;
        match profiles.GetLanguageProfileDescription(&clsid, language, &profile) {
            Ok(description) => println!("registered as {description:?}"),
            Err(error) => {
                println!("the profile is not registered: {error:?}");
                println!("run the installer first");
                return Ok(());
            }
        }
        println!(
            "enabled for this user: {:?}",
            profiles.IsEnabledLanguageProfile(&clsid, language, &profile)
        );

        let mut default_clsid = GUID::from_u128(0);
        let mut default_profile = GUID::from_u128(0);
        let default_result = profiles.GetDefaultLanguageProfile(
            language,
            &KEYBOARD,
            &mut default_clsid,
            &mut default_profile,
        );
        println!("default Bengali profile: {default_result:?}");
        println!("default profile: service {default_clsid:?}, profile {default_profile:?}");

        let mut before = TF_INPUTPROCESSORPROFILE::default();
        println!(
            "before switch: {:?}",
            manager.GetActiveProfile(&KEYBOARD, &mut before)
        );
        println!(
            "before profile: type {}, language {:#06x}, service {:?}, profile {:?}",
            before.dwProfileType, before.langid, before.clsid, before.guidProfile
        );
        if query_only {
            return Ok(());
        }

        let key = manager.ActivateProfile(
            TF_PROFILETYPE_INPUTPROCESSOR,
            language,
            &clsid,
            &profile,
            Default::default(),
            TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE | TF_IPPMF_FORSESSION,
        );
        println!("profile marked for activation: {key:?}");
        let language_result = profiles.ChangeCurrentLanguage(language);
        println!("current language set to {language:#06x}: {language_result:?}");
        let mut active = TF_INPUTPROCESSORPROFILE::default();
        println!(
            "active profile: {:?}",
            manager.GetActiveProfile(&KEYBOARD, &mut active)
        );
        println!(
            "type {}, language {:#06x}, service {:?}, profile {:?}",
            active.dwProfileType, active.langid, active.clsid, active.guidProfile
        );
        if active.clsid != clsid || active.guidProfile != profile {
            println!();
            println!("the shell keeps the active input method, so this check cannot switch it");
            println!("choose the language on the taskbar, or press Win+Space in a text field");
        }
    }
    Ok(())
}

/// Reads a class or profile id in the braced text form the registry uses.
#[cfg(windows)]
fn parse_guid(text: &str) -> windows::core::Result<windows::core::GUID> {
    let mut bytes = [0u8; 16];
    let mut digits = 0usize;
    for digit in text.bytes().filter(u8::is_ascii_hexdigit) {
        let value = (digit as char).to_digit(16).unwrap_or(0) as u8;
        bytes[digits / 2] = bytes[digits / 2] * 16 + value;
        digits += 1;
    }
    if digits != 32 {
        return Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_INVALIDARG,
        ));
    }
    Ok(windows::core::GUID::from_values(
        u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        u16::from_be_bytes([bytes[4], bytes[5]]),
        u16::from_be_bytes([bytes[6], bytes[7]]),
        [
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ],
    ))
}

#[cfg(not(windows))]
fn main() {
    println!("the text service only exists on Windows");
}
