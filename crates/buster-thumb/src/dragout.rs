//! Drag files out of the results into Explorer, a mail, a chat or any other drop target.
//!
//! The shell builds the data object (the same one Explorer drags), so the targets see real files. `drag_files` runs
//! the drag loop itself and returns when the mouse button is released or Esc is pressed: call it on a thread that has
//! initialised OLE and owns a message loop (the app's main thread), while the mouse button is held.

use windows::core::{implement, BOOL, HSTRING};
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK,
};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, DROPEFFECT, DROPEFFECT_COPY,
    DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
};

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(
        &self,
        escape_pressed: BOOL,
        key_state: MODIFIERKEYS_FLAGS,
    ) -> windows::core::HRESULT {
        if escape_pressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if key_state.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> windows::core::HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// The folder part of a path, lower-cased, for grouping.
fn folder_of(p: &str) -> String {
    p.rsplit_once('\\')
        .map_or("", |(d, _)| d)
        .to_ascii_lowercase()
}

/// Start dragging `paths`. Copy and link are always offered; `allow_move` also offers move (the target then decides,
/// as in Explorer). Items from different folders cannot share one shell data object, so only those in the first
/// item's folder are dragged when the shell refuses the mix. Returns whether something was dropped.
pub fn drag_files(paths: &[String], allow_move: bool) -> Result<bool, String> {
    if paths.is_empty() {
        return Err("nothing chosen".into());
    }
    unsafe {
        let _ = OleInitialize(None); // already done on the app's main thread; harmless then
    }
    let mut pidls: Vec<*mut ITEMIDLIST> = Vec::new();
    let result = (|| -> Result<bool, String> {
        let mut data: Option<IDataObject> = None;
        let mut sets: Vec<Vec<&String>> = vec![paths.iter().collect()];
        let first = folder_of(&paths[0]);
        sets.push(paths.iter().filter(|p| folder_of(p) == first).collect());
        sets.push(vec![&paths[0]]);
        for set in sets {
            for p in &pidls {
                unsafe { CoTaskMemFree(Some(*p as *const _)) };
            }
            pidls.clear();
            for p in &set {
                let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                unsafe { SHParseDisplayName(&HSTRING::from(p.as_str()), None, &mut pidl, 0, None) }
                    .map_err(|e| format!("{p}: {e}"))?;
                pidls.push(pidl);
            }
            let consts: Vec<*const ITEMIDLIST> = pidls.iter().map(|&p| p as *const _).collect();
            let got = unsafe { SHCreateShellItemArrayFromIDLists(&consts) }
                .and_then(|a| unsafe { a.BindToHandler::<_, IDataObject>(None, &BHID_DataObject) });
            if let Ok(d) = got {
                data = Some(d);
                break;
            }
        }
        let data = data.ok_or("Windows could not prepare those files for dragging")?;
        let source: IDropSource = Source.into();
        let mut allowed = DROPEFFECT_COPY | DROPEFFECT_LINK;
        if allow_move {
            allowed |= DROPEFFECT_MOVE;
        }
        let mut effect = DROPEFFECT_NONE;
        let hr = unsafe { DoDragDrop(&data, &source, allowed, &mut effect) };
        if hr == DRAGDROP_S_DROP {
            Ok(effect != DROPEFFECT_NONE)
        } else if hr == DRAGDROP_S_CANCEL {
            Ok(false)
        } else {
            Err(format!("the drag failed ({hr:?})"))
        }
    })();
    for p in pidls {
        unsafe { CoTaskMemFree(Some(p as *const _)) };
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_folder_ignoring_case() {
        assert_eq!(folder_of(r"C:\Users\Me\a.txt"), r"c:\users\me");
        assert_eq!(folder_of(r"C:\a.txt"), "c:");
        assert_eq!(folder_of("noslash"), "");
    }
}
