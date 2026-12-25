//! Self-contained native Windows installer & uninstaller for kYuutube.
//! Compiled with pure `std` (zero external crates).
//! Payload format appended to this executable:
//!   [installer_stub.exe][payload.tar.gz][u64 LE payload_len][b"KYUUINST"]

#![cfg_attr(not(test), windows_subsystem = "windows")]

use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
};

const MAGIC: &[u8; 8] = b"KYUUINST";
const APP_NAME: &str = "kYuutube";
const APP_VERSION: &str = "0.0.1";
const APP_PUBLISHER: &str = "thxrul";
const APP_EXE: &str = "kyuutube-desktop-spike.exe";
const UNINSTALL_EXE: &str = "Uninstall-kYuutube.exe";
const REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\kYuutube";

#[cfg(windows)]
const MB_OK: u32 = 0x0000_0000;
#[cfg(windows)]
const MB_YESNO: u32 = 0x0000_0004;
#[cfg(windows)]
const MB_ICONINFORMATION: u32 = 0x0000_0040;
#[cfg(windows)]
const MB_ICONERROR: u32 = 0x0000_0010;
#[cfg(windows)]
const IDYES: i32 = 6;

#[cfg(windows)]
extern "system" {
    fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
}

#[cfg(windows)]
fn msg_box(title: &str, text: &str, flags: u32) -> i32 {
    let t: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let m: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe { MessageBoxW(core::ptr::null_mut(), m.as_ptr(), t.as_ptr(), flags) }
}

#[cfg(not(windows))]
fn msg_box(_title: &str, _text: &str, _flags: u32) -> i32 {
    IDYES
}

fn default_install_dir() -> PathBuf {
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("Programs"));
    base.join("Programs").join(APP_NAME)
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn run_powershell(script: &str) -> Result<(), String> {
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .status()
        .map_err(|e| format!("Failed to invoke PowerShell: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("PowerShell command failed with {status}"))
    }
}

fn create_shortcuts(install_dir: &Path) -> Result<(), String> {
    let target = install_dir.join(APP_EXE);
    let target_s = ps_quote(&target.to_string_lossy());
    let work_s = ps_quote(&install_dir.to_string_lossy());
    let icon_s = ps_quote(&format!("{},0", target.to_string_lossy()));
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $paths = @( \
           (Join-Path ([Environment]::GetFolderPath('Programs')) 'kYuutube.lnk'), \
           (Join-Path ([Environment]::GetFolderPath('Desktop')) 'kYuutube.lnk') \
         ); \
         foreach ($lnkPath in $paths) {{ \
           $s = $ws.CreateShortcut($lnkPath); \
           $s.TargetPath = {target_s}; \
           $s.WorkingDirectory = {work_s}; \
           $s.IconLocation = {icon_s}; \
           $s.Description = 'kYuutube Desktop Music Client'; \
           $s.Save(); \
         }}"
    );
    run_powershell(&script)
}

fn remove_shortcuts() {
    let script = "$paths = @( \
        (Join-Path ([Environment]::GetFolderPath('Programs')) 'kYuutube.lnk'), \
        (Join-Path ([Environment]::GetFolderPath('Desktop')) 'kYuutube.lnk') \
      ); \
      foreach ($p in $paths) { if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force -ErrorAction SilentlyContinue } }";
    let _ = run_powershell(script);
}

fn register_uninstall(install_dir: &Path, total_bytes: u64) -> Result<(), String> {
    let app_exe = install_dir.join(APP_EXE);
    let uninst = install_dir.join(UNINSTALL_EXE);
    let kb = (total_bytes / 1024).max(1);
    let add = |name: &str, typ: &str, val: &str| -> Result<(), String> {
        let status = Command::new("reg.exe")
            .args(["add", REG_KEY, "/v", name, "/t", typ, "/d", val, "/f"])
            .status()
            .map_err(|e| format!("reg.exe failed: {e}"))?;
        if status.success() { Ok(()) } else { Err(format!("reg add {name} failed")) }
    };
    add("DisplayName", "REG_SZ", APP_NAME)?;
    add("DisplayVersion", "REG_SZ", APP_VERSION)?;
    add("Publisher", "REG_SZ", APP_PUBLISHER)?;
    add("InstallLocation", "REG_SZ", &install_dir.to_string_lossy())?;
    add("DisplayIcon", "REG_SZ", &format!("{},0", app_exe.to_string_lossy()))?;
    add("UninstallString", "REG_SZ", &format!("\"{}\" --uninstall", uninst.to_string_lossy()))?;
    add("EstimatedSize", "REG_DWORD", &kb.to_string())?;
    add("NoModify", "REG_DWORD", "1")?;
    add("NoRepair", "REG_DWORD", "1")?;
    Ok(())
}

fn unregister_uninstall() {
    let _ = Command::new("reg.exe").args(["delete", REG_KEY, "/f"]).status();
}

fn extract_payload(self_exe: &Path, install_dir: &Path) -> Result<(), String> {
    let mut file = File::open(self_exe).map_err(|e| format!("Cannot open installer: {e}"))?;
    let total_len = file.metadata().map_err(|e| format!("Cannot stat installer: {e}"))?.len();
    if total_len < 16 {
        return Err("Installer payload is missing or corrupted.".into());
    }
    file.seek(SeekFrom::End(-16)).map_err(|e| e.to_string())?;
    let mut footer = [0u8; 16];
    file.read_exact(&mut footer).map_err(|e| e.to_string())?;
    if &footer[8..16] != MAGIC {
        return Err("Invalid installer payload signature.".into());
    }
    let payload_len = u64::from_le_bytes(footer[0..8].try_into().unwrap());
    if payload_len == 0 || payload_len + 16 > total_len {
        return Err("Corrupted installer payload length.".into());
    }
    let payload_offset = total_len - 16 - payload_len;
    file.seek(SeekFrom::Start(payload_offset)).map_err(|e| e.to_string())?;

    let tmp_archive = env::temp_dir().join(format!("kyuutube-setup-{}.tar.gz", std::process::id()));
    let mut out = File::create(&tmp_archive).map_err(|e| format!("Cannot create temp archive: {e}"))?;
    let mut remaining = payload_len;
    let mut buf = vec![0u8; 256 * 1024];
    while remaining > 0 {
        let to_read = (remaining as usize).min(buf.len());
        let n = file.read(&mut buf[..to_read]).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("Unexpected end of installer payload.".into());
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        remaining -= n as u64;
    }
    drop(out);

    fs::create_dir_all(install_dir).map_err(|e| format!("Cannot create install folder: {e}"))?;
    let tar_path = PathBuf::from(r"C:\Windows\System32\tar.exe");
    let tar_cmd = if tar_path.is_file() { tar_path } else { PathBuf::from("tar.exe") };
    let status = Command::new(tar_cmd)
        .arg("-xzf")
        .arg(&tmp_archive)
        .arg("-C")
        .arg(install_dir)
        .status()
        .map_err(|e| format!("Failed to extract archive: {e}"))?;
    let _ = fs::remove_file(&tmp_archive);
    if !status.success() {
        return Err(format!("Extraction failed ({status})"));
    }
    Ok(())
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

fn do_install(install_dir: &Path, silent: bool, no_shortcuts: bool) -> Result<(), String> {
    if !silent {
        let prompt = format!(
            "Install {APP_NAME} v{APP_VERSION}?\n\nLocation:\n{}\n\nExisting sign-in data, playlists, and cache in %LOCALAPPDATA%\\kYuutube will be preserved.",
            install_dir.display()
        );
        if msg_box("kYuutube Setup", &prompt, MB_YESNO | MB_ICONINFORMATION) != IDYES {
            return Ok(());
        }
    }

    let self_exe = env::current_exe().map_err(|e| format!("Cannot locate installer binary: {e}"))?;
    extract_payload(&self_exe, install_dir)?;

    let uninst_dest = install_dir.join(UNINSTALL_EXE);
    if self_exe != uninst_dest {
        let _ = fs::copy(&self_exe, &uninst_dest);
    }

    if !no_shortcuts {
        let _ = create_shortcuts(install_dir);
        let _ = register_uninstall(install_dir, dir_size_bytes(install_dir));
    }

    if !silent {
        let done = format!(
            "{APP_NAME} v{APP_VERSION} has been installed successfully.\n\nLaunch {APP_NAME} now?"
        );
        if msg_box("kYuutube Setup Complete", &done, MB_YESNO | MB_ICONINFORMATION) == IDYES {
            let app_exe = install_dir.join(APP_EXE);
            let _ = Command::new(app_exe).current_dir(install_dir).spawn();
        }
    }
    Ok(())
}

fn do_uninstall(install_dir: &Path, silent: bool) -> Result<(), String> {
    if !silent {
        let prompt = format!(
            "Uninstall {APP_NAME} from:\n{}?\n\nYour user settings and playlists in %LOCALAPPDATA%\\kYuutube will NOT be deleted.",
            install_dir.display()
        );
        if msg_box("Uninstall kYuutube", &prompt, MB_YESNO | MB_ICONINFORMATION) != IDYES {
            return Ok(());
        }
    }

    remove_shortcuts();
    unregister_uninstall();

    // Remove installed app binaries directly.
    for file in [APP_EXE, "kyuutube-audio-spike.exe", "libmpv-2.dll", "WebView2Loader.dll", "SHA256SUMS.txt"] {
        let _ = fs::remove_file(install_dir.join(file));
    }

    // Schedule delayed removal of this running Uninstall-kYuutube.exe + install directory.
    let dir_s = install_dir.to_string_lossy();
    let script = format!(
        "Start-Sleep -Milliseconds 900; Remove-Item -LiteralPath {} -Recurse -Force -ErrorAction SilentlyContinue",
        ps_quote(&dir_s)
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .spawn();

    if !silent {
        msg_box("Uninstall kYuutube", "kYuutube has been uninstalled.", MB_OK | MB_ICONINFORMATION);
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut silent = false;
    let mut uninstall = false;
    let mut custom_dir: Option<PathBuf> = None;

    for arg in &args {
        let lower = arg.to_ascii_lowercase();
        if lower == "/s" || lower == "--silent" || lower == "-s" {
            silent = true;
        } else if lower == "--uninstall" || lower == "/uninstall" {
            uninstall = true;
        } else if let Some(rest) = arg.strip_prefix("/DIR=").or_else(|| arg.strip_prefix("--dir=")) {
            let trimmed = rest.trim_matches('"');
            if !trimmed.is_empty() {
                custom_dir = Some(PathBuf::from(trimmed));
            }
        }
    }

    let is_custom = custom_dir.is_some();
    let install_dir = custom_dir.unwrap_or_else(|| {
        if uninstall {
            env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .unwrap_or_else(default_install_dir)
        } else {
            default_install_dir()
        }
    });

    let res = if uninstall {
        do_uninstall(&install_dir, silent)
    } else {
        // Avoid polluting registry/shortcuts when silent-testing into a custom temp dir.
        do_install(&install_dir, silent, silent && is_custom)
    };

    if let Err(err) = res {
        if !silent {
            msg_box("kYuutube Setup Error", &err, MB_OK | MB_ICONERROR);
        }
        std::process::exit(1);
    }
}
