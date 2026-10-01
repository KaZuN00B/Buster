//! Installing, removing and describing the background service (see `buster_ntfs::service`).
//!
//! The service is this same program started by Windows with `--service`. Installing it needs administrator rights, which
//! the window does not have: it starts a copy of itself elevated (one UAC prompt) with `--service-install` or
//! `--service-remove`, which does the work and exits.

use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::Command;

pub const RUN: &str = "--service";
pub const INSTALL: &str = "--service-install";
pub const REMOVE: &str = "--service-remove";
const NAME: &str = buster_ntfs::service::SERVICE_NAME;
const NO_WINDOW: u32 = 0x0800_0000;

/// Run `sc.exe` with the arguments exactly as given; returns its exit code and output.
fn sc(args: &str) -> (i32, String) {
    match Command::new("sc.exe")
        .raw_arg(args)
        .creation_flags(NO_WINDOW)
        .output()
    {
        Ok(o) => (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).into_owned(),
        ),
        Err(e) => (-1, e.to_string()),
    }
}

/// The program path in a `sc qc` answer (`BINARY_PATH_NAME : "C:\..\Buster.exe" --service`).
fn binary_path(qc: &str) -> String {
    let line = qc
        .lines()
        .find(|l| l.trim_start().starts_with("BINARY_PATH_NAME"))
        .and_then(|l| l.split_once(':'))
        .map_or("", |(_, v)| v.trim());
    match line.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or("").to_string(),
        None => line.split(" --").next().unwrap_or("").to_string(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceInfo {
    installed: bool,
    /// Answering requests right now.
    running: bool,
    /// The program the service starts.
    path: String,
    /// The window itself has administrator rights (then it does not need the service).
    elevated: bool,
    /// The installed service starts this very copy of the program.
    this_copy: bool,
}

pub fn info() -> ServiceInfo {
    let (code, _) = sc(&format!("query {NAME}"));
    let installed = code == 0;
    let path = if installed {
        binary_path(&sc(&format!("qc {NAME}")).1)
    } else {
        String::new()
    };
    let this_copy =
        std::env::current_exe().is_ok_and(|e| e.to_string_lossy().eq_ignore_ascii_case(&path));
    ServiceInfo {
        installed,
        running: buster_ntfs::service_available(),
        path,
        elevated: buster_ntfs::is_elevated(),
        this_copy,
    }
}

/// Install (or re-point) and start the service. Runs elevated, in the copy started with `--service-install`.
pub fn install() -> i32 {
    let Ok(exe) = std::env::current_exe() else {
        return 2;
    };
    let bin = format!("\"\\\"{}\\\" {RUN}\"", exe.display());
    let (exists, _) = sc(&format!("query {NAME}"));
    let code = if exists == 0 {
        let _ = sc(&format!("stop {NAME}"));
        sc(&format!("config {NAME} binPath= {bin} start= auto")).0
    } else {
        sc(&format!(
            "create {NAME} binPath= {bin} start= auto obj= LocalSystem DisplayName= \"Buster file index service\""
        ))
        .0
    };
    if code != 0 {
        return code;
    }
    let _ = sc(&format!(
        "description {NAME} \"Reads the file table of your drives for Buster so that its window does not need administrator rights.\""
    ));
    // start again after a crash
    let _ = sc(&format!(
        "failure {NAME} reset= 86400 actions= restart/5000/restart/5000//"
    ));
    // a service that was stopped a moment ago may still be shutting down
    for _ in 0..10 {
        let (c, out) = sc(&format!("start {NAME}"));
        if c == 0 || out.contains("1056") {
            return 0;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    1
}

/// Stop and delete the service. Runs elevated, in the copy started with `--service-remove`.
pub fn remove() -> i32 {
    if sc(&format!("query {NAME}")).0 != 0 {
        return 0; // nothing installed
    }
    let _ = sc(&format!("stop {NAME}"));
    // a service that is deleted while it still runs stays listed until it has stopped
    for _ in 0..40 {
        let (code, out) = sc(&format!("query {NAME}"));
        if code != 0 || out.contains("STOPPED") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let (code, _) = sc(&format!("delete {NAME}"));
    code
}

/// Start a copy of this program elevated with `arg`, wait for it and return its exit code.
fn run_elevated(arg: &str) -> Result<u32, String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let (verb, file, params) = (wide("runas"), wide(&exe.to_string_lossy()), wide(arg));
    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file.as_ptr();
    sei.lpParameters = params.as_ptr();
    sei.nShow = 0;
    if unsafe { ShellExecuteExW(&mut sei) } == 0 || sei.hProcess.is_null() {
        return Err("Administrator permission was declined".into());
    }
    let mut code = 1u32;
    unsafe {
        WaitForSingleObject(sei.hProcess, 60_000);
        GetExitCodeProcess(sei.hProcess, &mut code);
        CloseHandle(sei.hProcess);
    }
    Ok(code)
}

#[tauri::command(async)]
pub fn service_info() -> ServiceInfo {
    info()
}

/// Install or remove the service from the window (one UAC prompt).
#[tauri::command(async)]
pub fn service_setup(install: bool) -> Result<ServiceInfo, String> {
    let code = run_elevated(if install { INSTALL } else { REMOVE })?;
    if code != 0 {
        return Err(format!(
            "Windows could not {} the service (code {code})",
            if install { "install" } else { "remove" }
        ));
    }
    // the service needs a moment to open its pipe, or to disappear from the list
    for _ in 0..30 {
        let i = info();
        if i.installed == install && i.running == install {
            return Ok(i);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Ok(info())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_path_is_read_from_the_service_config() {
        let qc = "[SC] QueryServiceConfig SUCCESS\n\nSERVICE_NAME: BusterIndexer\n        BINARY_PATH_NAME   : \"C:\\Program Files\\Buster\\Buster.exe\" --service\n        START_TYPE         : 2   AUTO_START\n";
        assert_eq!(binary_path(qc), r"C:\Program Files\Buster\Buster.exe");
        let plain = "        BINARY_PATH_NAME   : C:\\Tools\\buster.exe --service\n";
        assert_eq!(binary_path(plain), r"C:\Tools\buster.exe");
        assert_eq!(binary_path("nothing"), "");
    }
}
