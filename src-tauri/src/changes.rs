//! Rename and delete (to the Recycle Bin) from the results list. Off unless Settings, General, "Rename and delete
//! files" is on. Like every other file command, the paths come from the backend's search session, never from the page.

use crate::{path_for, paths_of, recycle, AppState};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::State;

/// Most items one delete may name.
const MAX_TRASH: usize = 200;

fn allowed(state: &AppState) -> Result<(), String> {
    if state.settings.lock().unwrap().general.native_changes {
        Ok(())
    } else {
        Err("Turn on Settings, General, Rename and delete files first".into())
    }
}

/// Why `name` cannot be a file name on Windows, if so.
fn bad_name(name: &str) -> Option<&'static str> {
    const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    if name.is_empty() || name.chars().count() > 255 {
        return Some("The name must be between 1 and 255 characters");
    }
    if name
        .chars()
        .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return Some("A name cannot contain < > : \" / \\ | ? * or control characters");
    }
    if name.ends_with([' ', '.']) || name.starts_with(' ') {
        return Some("A name cannot start with a space or end with a space or a dot");
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let numbered = |p: &str| {
        stem.strip_prefix(p)
            .is_some_and(|n| n.len() == 1 && n != "0" && n.as_bytes()[0].is_ascii_digit())
    };
    if RESERVED.contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        return Some("Windows reserves that name");
    }
    None
}

/// Rename the file or folder at `old` within its folder. Never replaces something that already exists.
fn rename_in_place(old: &Path, name: &str) -> Result<PathBuf, String> {
    if let Some(why) = bad_name(name) {
        return Err(why.into());
    }
    let new = old.parent().ok_or("That item has no folder")?.join(name);
    let same = new.to_string_lossy().to_lowercase() == old.to_string_lossy().to_lowercase();
    // a change of letter case is a rename of the same item; anything else must not land on an existing one
    if !same && std::fs::symlink_metadata(&new).is_ok() {
        return Err("Something with that name already exists in the folder".into());
    }
    std::fs::rename(old, &new).map_err(|e| format!("Could not rename: {e}"))?;
    Ok(new)
}

/// Rename the row at `pos`; returns the new full path.
#[tauri::command(async)]
pub fn rename_item(
    state: State<'_, AppState>,
    seq: u64,
    pos: u32,
    name: String,
) -> Result<String, String> {
    allowed(&state)?;
    let old = path_for(&state, seq, pos)?;
    rename_in_place(Path::new(&old), name.trim()).map(|p| p.to_string_lossy().into_owned())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashReply {
    trashed: usize,
    /// One line per item that was not moved.
    failed: Vec<String>,
}

/// Move the chosen rows to the Recycle Bin (Windows asks first when a drive has none, so nothing is destroyed silently).
#[tauri::command(async)]
pub fn trash_items(
    state: State<'_, AppState>,
    seq: u64,
    positions: Vec<u32>,
) -> Result<TrashReply, String> {
    allowed(&state)?;
    if positions.len() > MAX_TRASH {
        return Err(format!("Choose at most {MAX_TRASH} items"));
    }
    let (mut trashed, mut failed) = (0, Vec::new());
    for p in paths_of(&state, seq, &positions)? {
        if p.len() <= 3 {
            failed.push(format!("{p}: a drive cannot be deleted"));
        } else if std::fs::symlink_metadata(&p).is_err() {
            failed.push(format!("{p}: no longer there"));
        } else {
            match recycle(&p) {
                Ok(()) => trashed += 1,
                Err(e) => failed.push(format!("{p}: {e}")),
            }
        }
    }
    Ok(TrashReply { trashed, failed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_windows_would_refuse() {
        for ok in [
            "a.txt",
            "report (final).docx",
            ".gitignore",
            "console.log",
            "COM10",
            "LPT0",
            "é ü.md",
        ] {
            assert_eq!(bad_name(ok), None, "{ok}");
        }
        for bad in [
            "", "a/b", "a\\b", "x:y", "a?", "q*", "tab\t", " lead", "trail ", "dot.", "CON",
            "con.txt", "Nul", "COM1", "lpt9.log",
        ] {
            assert!(bad_name(bad).is_some(), "{bad}");
        }
        assert!(bad_name(&"x".repeat(256)).is_some());
    }

    #[test]
    fn rename_keeps_the_folder_and_never_overwrites() {
        let d = std::env::temp_dir().join(format!("buster-rename-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("a.txt"), d.join("b.txt"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert!(
            rename_in_place(&a, "b.txt").is_err(),
            "an existing name is refused"
        );
        assert_eq!(
            std::fs::read_to_string(&b).unwrap(),
            "b",
            "and nothing is overwritten"
        );
        let c = rename_in_place(&a, "c.txt").unwrap();
        assert_eq!(c, d.join("c.txt"));
        assert!(!a.exists() && c.exists());
        let upper = rename_in_place(&c, "C.TXT").unwrap();
        assert!(upper.exists(), "a change of case is allowed");
        assert!(rename_in_place(&upper, "..\\up.txt").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
