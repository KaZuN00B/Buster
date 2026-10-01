//! Start a program with a restricted copy of this process's token, for testing the window without administrator rights
//! on a PC where UAC is off (so that every program of an administrator account is elevated):
//! `run_restricted PROGRAM [ARGS...]`.
//!
//! The Administrators group becomes deny-only and the privileges are removed, so raw volumes cannot be opened, as in a
//! program started without elevation.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows_sys::Win32::Security::{
    CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, SID_AND_ATTRIBUTES, TOKEN_ASSIGN_PRIMARY,
    TOKEN_DUPLICATE, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, OpenProcessToken, PROCESS_INFORMATION, STARTUPINFOW,
};

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain([0]).collect()
}

fn sid(s: &str) -> *mut std::ffi::c_void {
    let mut out = std::ptr::null_mut();
    assert!(
        unsafe { ConvertStringSidToSidW(wide(s).as_ptr(), &mut out) } != 0,
        "SID {s}"
    );
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: run_restricted PROGRAM [ARGS...]");
        std::process::exit(2);
    }
    unsafe {
        let mut me = std::ptr::null_mut();
        let want = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY;
        assert!(
            OpenProcessToken(GetCurrentProcess(), want, &mut me) != 0,
            "open token"
        );
        let admins = sid("S-1-5-32-544");
        let deny = [SID_AND_ATTRIBUTES {
            Sid: admins,
            Attributes: 0,
        }];
        let mut restricted = std::ptr::null_mut();
        assert!(
            CreateRestrictedToken(
                me,
                DISABLE_MAX_PRIVILEGE,
                1,
                deny.as_ptr(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                &mut restricted
            ) != 0,
            "restrict: {}",
            GetLastError()
        );
        let mut cmd: Vec<u16> = wide(
            &args
                .iter()
                .map(|a| {
                    if a.contains(' ') {
                        format!("\"{a}\"")
                    } else {
                        a.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
        );
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessAsUserW(
            restricted,
            std::ptr::null(),
            cmd.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            0,
            std::ptr::null(),
            std::ptr::null(),
            &si,
            &mut pi,
        );
        if ok == 0 {
            eprintln!("could not start: error {}", GetLastError());
            std::process::exit(1);
        }
        println!("started pid {}", pi.dwProcessId);
        CloseHandle(pi.hProcess);
        CloseHandle(pi.hThread);
        CloseHandle(restricted);
        CloseHandle(me);
        LocalFree(admins);
    }
}
