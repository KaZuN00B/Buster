//! A window that accepts file drops, for testing drag-out from the real app:
//! `drop_target X Y W H SECONDS` (physical pixels). Prints `READY`, then `RECEIVED <path>` for every dropped file, then
//! `DONE` after SECONDS.

use std::io::Write;
use std::time::{Duration, Instant};
use windows::core::{implement, w, Ref, Result};
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, CF_HDROP, DROPEFFECT,
    DROPEFFECT_COPY,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, PeekMessageW, SetProcessDPIAware, TranslateMessage, MSG,
    PM_REMOVE, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

#[implement(IDropTarget)]
struct Target;

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe { *effect = DROPEFFECT_COPY };
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { *effect = DROPEFFECT_COPY };
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe { *effect = DROPEFFECT_COPY };
        let fmt = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let medium: STGMEDIUM = unsafe { data.as_ref().unwrap().GetData(&fmt)? };
        let hdrop = HDROP(unsafe { medium.u.hGlobal }.0);
        let n = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
        for i in 0..n {
            let mut buf = [0u16; 520];
            let len = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) } as usize;
            println!("RECEIVED {}", String::from_utf16_lossy(&buf[..len]));
            let _ = std::io::stdout().flush();
        }
        Ok(())
    }
}

fn main() {
    let a: Vec<i32> = std::env::args()
        .skip(1)
        .map(|s| s.parse().unwrap_or(0))
        .collect();
    let [x, y, w_, h, secs] = a[..] else {
        eprintln!("usage: drop_target X Y W H SECONDS");
        std::process::exit(2);
    };
    unsafe {
        let _ = SetProcessDPIAware();
        let _ = OleInitialize(None);
        let hwnd: HWND = CreateWindowExW(
            WS_EX_TOPMOST,
            w!("BUTTON"),
            w!("drop here"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            w_,
            h,
            None,
            None,
            None,
            None,
        )
        .expect("window");
        let target: IDropTarget = Target.into();
        RegisterDragDrop(hwnd, &target).expect("register drop target");
        println!("READY");
        let _ = std::io::stdout().flush();
        let end = Instant::now() + Duration::from_secs(secs.max(1) as u64);
        let mut msg = MSG::default();
        while Instant::now() < end {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("DONE");
    }
}
