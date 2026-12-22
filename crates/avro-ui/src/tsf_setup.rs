//! The self-contained TSF registration helper behind `--install-tsf` and
//! `--uninstall-tsf`.
//!
//! Windows only exposes an IME that is registered machine-wide, so the helper
//! asks for administrator rights, copies the shipped `avro_tsf.dll` into the
//! system directories, registers it with `regsvr32`, and adds or removes the
//! Bengali (Bangladesh) language profile through Windows PowerShell's
//! international module. Nothing is kept beside the executable: the helper is
//! this binary itself under an internal flag.

const ADD_PROFILE_SCRIPT: &str = r"$ErrorActionPreference = 'Stop'
$TipId = '0845:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}'
function Add-RegisteredBengaliProfiles {
    param([System.Collections.ArrayList] $BengaliTips)
    $hives = @('HKLM:\SOFTWARE\Microsoft\CTF\TIP', 'HKCU:\SOFTWARE\Microsoft\CTF\TIP')
    foreach ($hive in $hives) {
        if (-not (Test-Path $hive)) { continue }
        foreach ($tip in Get-ChildItem $hive -ErrorAction SilentlyContinue) {
            $languageProfiles = Join-Path $tip.PSPath 'LanguageProfile\0x00000845'
            if (-not (Test-Path $languageProfiles)) { continue }
            foreach ($profile in Get-ChildItem $languageProfiles -ErrorAction SilentlyContinue) {
                if ($profile.PSChildName -notmatch '^\{[0-9A-Fa-f-]{36}\}$') { continue }
                $values = Get-ItemProperty $profile.PSPath -ErrorAction SilentlyContinue
                if ($values.Enable -eq 0) { continue }
                $id = '0845:' + $tip.PSChildName + $profile.PSChildName
                if (-not ($BengaliTips -contains $id)) { $BengaliTips.Add($id) | Out-Null }
            }
        }
    }
}
$list = Get-WinUserLanguageList
$english = $list | Where-Object { $_.LanguageTag -eq 'en-US' } | Select-Object -First 1
if (-not $english) {
    $english = (New-WinUserLanguageList 'en-US')[0]
    $list.Insert(0, $english)
}
$bengali = $list | Where-Object { $_.LanguageTag -eq 'bn-BD' } | Select-Object -First 1
if (-not $bengali) {
    $bengali = (New-WinUserLanguageList 'bn-BD')[0]
    $list.Add($bengali)
}
$bengaliTips = $bengali.PSObject.Properties['InputMethodTips'].Value
if (-not ($bengaliTips -contains $TipId)) { $bengaliTips.Add($TipId) | Out-Null }
Add-RegisteredBengaliProfiles -BengaliTips $bengaliTips
Set-WinUserLanguageList $list -Force
";

const REMOVE_PROFILE_SCRIPT: &str = r"$ErrorActionPreference = 'Stop'
$TipId = '0845:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}'
$list = Get-WinUserLanguageList
$bengali = $list | Where-Object { $_.LanguageTag -eq 'bn-BD' }
if ($bengali -and ($bengali.InputMethodTips -contains $TipId)) {
    $bengali.InputMethodTips.Remove($TipId) | Out-Null
    Set-WinUserLanguageList $list -Force
}
";

/// Installs `avro_tsf.dll` beside this executable, registers it, and adds the
/// Avro Bengali profile to the current user's language list.
///
/// # Errors
///
/// When elevation is declined, the DLL is missing, registration fails, or the
/// language list cannot be updated.
pub fn install() -> Result<(), String> {
    imp::install()
}

/// Removes the language profile, unregisters the text service, and deletes the
/// installed DLLs and stale icon files.
///
/// # Errors
///
/// When elevation is declined or removing the registration fails.
pub fn uninstall() -> Result<(), String> {
    imp::uninstall()
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn install() -> Result<(), String> {
        Err(String::from(
            "TSF registration is only available on Windows.",
        ))
    }

    pub(super) fn uninstall() -> Result<(), String> {
        Err(String::from(
            "TSF registration is only available on Windows.",
        ))
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::{OsStr, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::{ADD_PROFILE_SCRIPT, REMOVE_PROFILE_SCRIPT};

    const SW_SHOWNORMAL: i32 = 1;
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: u32 = 20;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: isize, access: u32, token: *mut isize) -> i32;
        fn GetTokenInformation(
            token: isize,
            class: u32,
            information: *mut c_void,
            length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: isize,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_command: i32,
        ) -> isize;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn CloseHandle(handle: isize) -> i32;
        fn GetLocalTime(time: *mut WinSystemTime);
    }

    #[repr(C)]
    struct TokenElevation {
        elevated: u32,
    }

    #[repr(C)]
    struct WinSystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn is_elevated() -> bool {
        let mut token = 0;
        // SAFETY: `token` is a live out-value and the current process pseudo
        // handle is valid for the call.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
            return false;
        }
        let mut elevation = TokenElevation { elevated: 0 };
        let mut length = 0;
        let size = u32::try_from(std::mem::size_of::<TokenElevation>()).unwrap_or(4);
        // SAFETY: `elevation` is a live out-buffer of the stated size.
        let ok = unsafe {
            GetTokenInformation(
                token,
                TOKEN_ELEVATION_CLASS,
                (&raw mut elevation).cast::<c_void>(),
                size,
                &raw mut length,
            )
        } != 0;
        // SAFETY: `token` was returned by OpenProcessToken.
        unsafe { CloseHandle(token) };
        ok && elevation.elevated != 0
    }

    fn relaunch_elevated(uninstall: bool) -> Result<(), String> {
        let exe = std::env::current_exe()
            .map_err(|error| format!("could not locate this executable: {error}"))?;
        let operation = wide(OsStr::new("runas"));
        let file = wide(exe.as_os_str());
        let parameter = if uninstall {
            "--uninstall-tsf"
        } else {
            "--install-tsf"
        };
        let parameters = wide(OsStr::new(parameter));
        println!("Asking Windows for administrator rights...");
        // SAFETY: all strings are live and NUL-terminated for the call.
        let result = unsafe {
            ShellExecuteW(
                0,
                operation.as_ptr(),
                file.as_ptr(),
                parameters.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if result > 32 {
            Ok(())
        } else {
            Err(String::from(
                "Administrator rights are required; the UAC prompt was cancelled or unavailable.",
            ))
        }
    }

    fn system_root() -> PathBuf {
        std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
    }

    fn timestamp() -> String {
        let mut time = WinSystemTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        // SAFETY: `time` is a live out-structure.
        unsafe { GetLocalTime(&raw mut time) };
        format!(
            "{:04}{:02}{:02}{:02}{:02}{:02}",
            time.year, time.month, time.day, time.hour, time.minute, time.second
        )
    }

    fn find_dlls() -> Result<(PathBuf, Option<PathBuf>), String> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .ok_or_else(|| String::from("could not locate the executable folder."))?;
        let x64_candidates = [
            exe_dir.join("avro_tsf.dll"),
            exe_dir.join("x64").join("avro_tsf.dll"),
        ];
        let x64 = x64_candidates
            .into_iter()
            .find(|path| path.is_file())
            .ok_or_else(|| {
                format!(
                    "avro_tsf.dll was not found beside this executable ({}).",
                    exe_dir.display()
                )
            })?;
        let x86_candidates = [
            exe_dir.join("x86").join("avro_tsf.dll"),
            exe_dir.join("avro_tsf_x86.dll"),
        ];
        let x86 = x86_candidates.into_iter().find(|path| path.is_file());
        Ok((x64, x86))
    }

    fn install_dll(source: &Path, destination: &Path) -> Result<(), String> {
        match std::fs::copy(source, destination) {
            Ok(_) => Ok(()),
            Err(first_error) => {
                if !destination.is_file() {
                    return Err(format!(
                        "could not copy {} to {}: {first_error}",
                        source.display(),
                        destination.display()
                    ));
                }
                let backup =
                    destination.with_file_name(format!("avro_tsf.previous.{}.dll", timestamp()));
                std::fs::rename(destination, &backup).map_err(|error| {
                    format!("the installed DLL is in use and could not be moved aside: {error}")
                })?;
                std::fs::copy(source, destination).map_err(|error| {
                    format!(
                        "could not copy {} to {}: {error}",
                        source.display(),
                        destination.display()
                    )
                })?;
                println!(
                    "The previous DLL was in use and is kept as {}.",
                    backup.display()
                );
                Ok(())
            }
        }
    }

    fn regsvr32(program: &Path, dll: &Path, unregister: bool) -> Result<(), String> {
        let mut command = Command::new(program);
        command.arg("/s");
        if unregister {
            command.arg("/u");
        }
        command.arg(dll).creation_flags(CREATE_NO_WINDOW);
        let status = command
            .status()
            .map_err(|error| format!("could not run {}: {error}", program.display()))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "registration failed for {} with exit code {}",
                dll.display(),
                status.code().unwrap_or(-1)
            ))
        }
    }

    fn windows_powershell() -> PathBuf {
        let path = system_root()
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if path.is_file() {
            path
        } else {
            PathBuf::from("powershell.exe")
        }
    }

    fn run_profile_script(script: &str) -> Result<(), String> {
        let path = std::env::temp_dir().join(format!(
            "avro-tsf-profile-{}-{}.ps1",
            std::process::id(),
            timestamp()
        ));
        std::fs::write(&path, script)
            .map_err(|error| format!("could not write the profile script: {error}"))?;
        let output = Command::new(windows_powershell())
            .arg("-NoProfile")
            .arg("-ExecutionPolicy")
            .arg("Bypass")
            .arg("-File")
            .arg(&path)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = std::fs::remove_file(&path);
        let output = output.map_err(|error| format!("could not run PowerShell: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let detail = if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            };
            Err(format!(
                "the language profile could not be updated: {detail}"
            ))
        }
    }

    pub(super) fn install() -> Result<(), String> {
        if !is_elevated() {
            return relaunch_elevated(false);
        }
        let (x64, x86) = find_dlls()?;
        let root = system_root();
        let system64 = root.join("System32");
        let system32 = root.join("SysWOW64");
        let destination64 = system64.join("avro_tsf.dll");
        install_dll(&x64, &destination64)?;
        let _ = std::fs::remove_file(system64.join("avro_tsf.ico"));
        if let Some(x86) = x86 {
            let destination86 = system32.join("avro_tsf.dll");
            install_dll(&x86, &destination86)?;
            let _ = std::fs::remove_file(system32.join("avro_tsf.ico"));
            regsvr32(&system64.join("regsvr32.exe"), &destination64, false)?;
            regsvr32(&system32.join("regsvr32.exe"), &destination86, false)?;
        } else {
            println!("No 32-bit avro_tsf.dll was found; installing the 64-bit text service only.");
            regsvr32(&system64.join("regsvr32.exe"), &destination64, false)?;
        }
        run_profile_script(ADD_PROFILE_SCRIPT)?;
        println!("Avro Bengali is installed.");
        println!(
            "Press Win+Space, or click the input indicator, and pick Bengali (Bangladesh) - Avro Bengali."
        );
        println!("Restart any application that was already open so it loads this build.");
        Ok(())
    }

    pub(super) fn uninstall() -> Result<(), String> {
        if !is_elevated() {
            return relaunch_elevated(true);
        }
        run_profile_script(REMOVE_PROFILE_SCRIPT)?;
        let root = system_root();
        let system64 = root.join("System32");
        let system32 = root.join("SysWOW64");
        for (program, dll) in [
            (system64.join("regsvr32.exe"), system64.join("avro_tsf.dll")),
            (system32.join("regsvr32.exe"), system32.join("avro_tsf.dll")),
        ] {
            if dll.is_file() {
                regsvr32(&program, &dll, true)?;
            }
        }
        for path in [
            system64.join("avro_tsf.dll"),
            system32.join("avro_tsf.dll"),
            system64.join("avro_tsf.ico"),
            system32.join("avro_tsf.ico"),
        ] {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!("could not remove {}: {error}", path.display()));
                }
            }
        }
        println!("Avro Bengali removed.");
        Ok(())
    }
}
