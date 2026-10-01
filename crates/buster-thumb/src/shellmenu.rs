//! The Windows Explorer context menu for files: Open with, Send to, Properties and the entries that installed programs add.
//!
//! One long-lived thread owns a hidden window and shows the menu there: the menu's owner-draw submenus (Send to, Open with)
//! send their messages to that window, and commands such as Properties need the thread that invoked them to stay alive.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::time::Duration;
use windows::core::{w, Interface, HSTRING, PCSTR, PCWSTR, PSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, IContextMenu, IContextMenu2, IContextMenu3, SHCreateShellItemArrayFromIDLists,
    SHParseDisplayName, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFOEX,
    GCS_VERBW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DeleteMenu, DestroyMenu, DispatchMessageW,
    GetCursorPos, GetMenuItemCount, GetMenuItemID, GetMenuState, PeekMessageW, PostMessageW,
    RegisterClassW, SetForegroundWindow, TrackPopupMenuEx, TranslateMessage, MF_BYPOSITION,
    MF_SEPARATOR, MSG, PM_REMOVE, SW_SHOWNORMAL, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_DRAWITEM,
    WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR, WM_NULL, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// `CMIC_MASK_UNICODE` (the `lpVerbW` and `lpDirectoryW` fields are valid).
const CMIC_UNICODE: u32 = 0x4000;

/// Commands that change files. Left out unless the caller allows them.
const CHANGING: [&str; 5] = ["delete", "cut", "rename", "paste", "link"];

struct Job {
    paths: Vec<String>,
    extended: bool,
    allow_changes: bool,
    reply: Sender<Result<(), String>>,
}

thread_local! {
    /// The menu that is on screen, so the window procedure can hand it the owner-draw messages.
    static LIVE: RefCell<Option<(IContextMenu2, Option<IContextMenu3>)>> = const { RefCell::new(None) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if matches!(
        msg,
        WM_INITMENUPOPUP | WM_MEASUREITEM | WM_DRAWITEM | WM_MENUCHAR
    ) {
        let handled = LIVE.with(|l| {
            let l = l.borrow();
            let (c2, c3) = l.as_ref()?;
            if let Some(c3) = c3 {
                let mut res = LRESULT(0);
                c3.HandleMenuMsg2(msg, wp, lp, Some(&mut res)).ok()?;
                Some(res)
            } else if msg != WM_MENUCHAR {
                c2.HandleMenuMsg(msg, wp, lp).ok()?;
                Some(LRESULT(0))
            } else {
                None
            }
        });
        if let Some(r) = handled {
            return r;
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Show the Explorer menu for `paths` at the mouse position and run the command the user picks. Returns when the menu is
/// closed (the command itself may keep running). `extended` adds the entries Explorer shows with Shift held.
pub fn show_shell_menu(
    paths: &[String],
    extended: bool,
    allow_changes: bool,
) -> Result<(), String> {
    static TX: OnceLock<Sender<Job>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let hwnd = make_window();
            loop {
                match rx.recv_timeout(Duration::from_millis(30)) {
                    Ok(job) => {
                        let r = hwnd
                            .ok_or("could not create the menu window".to_string())
                            .and_then(|h| run(h, &job));
                        let _ = job.reply.send(r);
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => break,
                }
                // windows that a command opened on this thread (an "Open with" list, say) need their messages
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });
        tx
    });
    let (reply, wait) = channel();
    tx.send(Job {
        paths: paths.to_vec(),
        extended,
        allow_changes,
        reply,
    })
    .map_err(|_| "the menu thread stopped".to_string())?;
    wait.recv()
        .map_err(|_| "the menu thread stopped".to_string())?
}

unsafe fn make_window() -> Option<HWND> {
    let hinst = GetModuleHandleW(None).ok()?;
    let class = w!("BusterShellMenuHost");
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: hinst.into(),
        lpszClassName: class,
        ..Default::default()
    });
    CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class,
        w!(""),
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        Some(hinst.into()),
        None,
    )
    .ok()
}

/// The menu verb ("open", "delete") of command `id`, if the handler names it.
unsafe fn verb(cm: &IContextMenu, id: u32) -> Option<String> {
    let mut buf = [0u16; 64];
    cm.GetCommandString(
        id as usize,
        GCS_VERBW,
        None,
        PSTR(buf.as_mut_ptr() as *mut u8),
        buf.len() as u32,
    )
    .ok()?;
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]).to_lowercase())
}

/// Remove the commands that change files, then any separator left at an end or doubled.
unsafe fn strip_changes(menu: windows::Win32::UI::WindowsAndMessaging::HMENU, cm: &IContextMenu) {
    for pos in (0..GetMenuItemCount(Some(menu)).max(0) as u32).rev() {
        let id = GetMenuItemID(menu, pos as i32);
        if (1..0x8000).contains(&id)
            && verb(cm, id - 1).is_some_and(|v| CHANGING.contains(&v.as_str()))
        {
            let _ = DeleteMenu(menu, pos, MF_BYPOSITION);
        }
    }
    let is_sep = |pos: u32| {
        GetMenuState(menu, pos, MF_BYPOSITION) & MF_SEPARATOR.0 != 0
            && GetMenuState(menu, pos, MF_BYPOSITION) != u32::MAX
    };
    loop {
        let n = GetMenuItemCount(Some(menu)).max(0) as u32;
        let bad = (0..n).find(|&p| is_sep(p) && (p == 0 || p + 1 == n || is_sep(p - 1)));
        match bad {
            Some(p) => {
                let _ = DeleteMenu(menu, p, MF_BYPOSITION);
            }
            None => break,
        }
    }
}

unsafe fn run(hwnd: HWND, job: &Job) -> Result<(), String> {
    if job.paths.is_empty() {
        return Err("nothing chosen".into());
    }
    let mut pidls: Vec<*mut ITEMIDLIST> = Vec::new();
    let result = (|| -> Result<(), String> {
        for p in &job.paths {
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(p.as_str()), None, &mut pidl, 0, None)
                .map_err(|e| format!("{p}: {e}"))?;
            pidls.push(pidl);
        }
        let consts: Vec<*const ITEMIDLIST> = pidls.iter().map(|&p| p as *const _).collect();
        let items = SHCreateShellItemArrayFromIDLists(&consts).map_err(|e| e.to_string())?;
        // items from different folders cannot share one menu: fall back to the first item alone
        let cm: IContextMenu = match items.BindToHandler(None, &BHID_SFUIObject) {
            Ok(c) => c,
            Err(_) => {
                let one =
                    SHCreateShellItemArrayFromIDLists(&consts[..1]).map_err(|e| e.to_string())?;
                one.BindToHandler(None, &BHID_SFUIObject)
                    .map_err(|e| e.to_string())?
            }
        };
        let menu = CreatePopupMenu().map_err(|e| e.to_string())?;
        let flags = if job.extended {
            CMF_NORMAL | CMF_EXTENDEDVERBS
        } else {
            CMF_NORMAL
        };
        cm.QueryContextMenu(menu, 0, 1, 0x7FFF, flags)
            .ok()
            .map_err(|e| e.to_string())?;
        if !job.allow_changes {
            strip_changes(menu, &cm);
        }
        let c2: IContextMenu2 = cm.cast().map_err(|e| e.to_string())?;
        LIVE.with(|l| *l.borrow_mut() = Some((c2, cm.cast::<IContextMenu3>().ok())));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            at.x,
            at.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = DestroyMenu(menu);
        if cmd.0 > 0 {
            let id = (cmd.0 - 1) as usize;
            let info = CMINVOKECOMMANDINFOEX {
                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                fMask: CMIC_UNICODE | CMIC_MASK_PTINVOKE,
                hwnd,
                lpVerb: PCSTR(id as *const u8),
                lpVerbW: PCWSTR(id as *const u16),
                nShow: SW_SHOWNORMAL.0,
                ptInvoke: at,
                ..Default::default()
            };
            cm.InvokeCommand(&info as *const _ as *const _)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    for p in pidls {
        CoTaskMemFree(Some(p as *const c_void));
    }
    result
}
