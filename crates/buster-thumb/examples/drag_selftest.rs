//! Manual check of the drag-out code against a real drop target (it moves the mouse pointer for about a second):
//! `cargo run -p buster-thumb --example drag_selftest`
//!
//! It opens a small window that accepts file drops, presses the left mouse button on it, starts `drag_files` for a temp
//! file while the button is down, moves a little and releases. The window must receive that file as a CF_HDROP drop.

use std::sync::{Arc, Mutex};
use std::time::Duration;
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
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, PeekMessageW, SetCursorPos, TranslateMessage, MSG,
    PM_REMOVE, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

#[implement(IDropTarget)]
struct Target {
    got: Arc<Mutex<Vec<String>>>,
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        println!("DragEnter");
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
        println!("Drop");
        unsafe { *effect = DROPEFFECT_COPY };
        let fmt = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let medium: STGMEDIUM = match unsafe { data.as_ref().unwrap().GetData(&fmt) } {
            Ok(m) => m,
            Err(e) => {
                println!("GetData failed: {e}");
                return Err(e);
            }
        };
        let hdrop = HDROP(unsafe { medium.u.hGlobal }.0);
        let n = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
        for i in 0..n {
            let mut buf = [0u16; 520];
            let len = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) } as usize;
            self.got
                .lock()
                .unwrap()
                .push(String::from_utf16_lossy(&buf[..len]));
        }
        Ok(())
    }
}

fn mouse(flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
}

fn main() {
    let file = std::env::temp_dir().join("buster drag selftest.txt");
    std::fs::write(&file, "x").unwrap();
    unsafe {
        let _ = OleInitialize(None);
        let hwnd: HWND = CreateWindowExW(
            WS_EX_TOPMOST,
            w!("BUTTON"),
            w!("drop here"),
            WS_POPUP | WS_VISIBLE,
            100,
            100,
            300,
            300,
            None,
            None,
            None,
            None,
        )
        .expect("window");
        let got = Arc::new(Mutex::new(Vec::new()));
        let target: IDropTarget = Target { got: got.clone() }.into();
        RegisterDragDrop(hwnd, &target).expect("register drop target");
        let _ = SetCursorPos(250, 250);
        std::thread::sleep(Duration::from_millis(300));
        mouse(MOUSEEVENTF_LEFTDOWN);
        // let this thread's input state see the button go down, as a real window loop would
        let mut msg = MSG::default();
        for _ in 0..20 {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(400));
            for step in 0..8 {
                let _ = SetCursorPos(250 + step * 3, 250 + step * 3);
                std::thread::sleep(Duration::from_millis(50));
            }
            mouse(MOUSEEVENTF_LEFTUP);
        });
        let r = buster_thumb::drag_files(&[file.to_string_lossy().into_owned()], false);
        println!("drag_files: {r:?}");
        let got = got.lock().unwrap();
        println!("target received: {got:?}");
        let ok =
            matches!(r, Ok(true)) && got.len() == 1 && got[0].ends_with("buster drag selftest.txt");
        println!("{}", if ok { "OK" } else { "FAILED" });
        let _ = std::fs::remove_file(&file);
        std::process::exit(if ok { 0 } else { 1 });
    }
}
