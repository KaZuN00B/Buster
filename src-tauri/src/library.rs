//! Files the user pinned and files opened from Buster. Paths come from the backend's own search sessions (or from this
//! file), never from the page: the page only says which row or list position it means.

use crate::{paths_of, AppState};
use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Mutex;
use tauri::State;

const MAX_PINNED: usize = 100;
const MAX_RECENT: usize = 30;
const MAX_PATH: usize = 1024;

#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
struct Data {
    /// In the order they were pinned.
    pinned: Vec<String>,
    /// Newest first.
    recent: Vec<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

impl Data {
    /// Add paths to the pinned list; returns how many were new. A full list takes no more.
    fn pin(&mut self, paths: &[String]) -> usize {
        let mut added = 0;
        for p in paths {
            if p.len() > MAX_PATH
                || self.pinned.len() >= MAX_PINNED
                || self.pinned.iter().any(|q| same(p, q))
            {
                continue;
            }
            self.pinned.push(p.clone());
            added += 1;
        }
        added
    }

    fn opened(&mut self, path: &str) {
        if path.len() > MAX_PATH {
            return;
        }
        self.recent.retain(|q| !same(path, q));
        self.recent.insert(0, path.to_string());
        self.recent.truncate(MAX_RECENT);
    }

    /// Drop anything a hand-edited file could make unsafe or silly.
    fn clean(mut self) -> Data {
        let ok = |p: &String| {
            p.len() <= MAX_PATH
                && p.as_bytes().get(1) == Some(&b':')
                && !p.contains(['\0', '\n', '\r'])
        };
        self.pinned.retain(ok);
        self.recent.retain(ok);
        self.pinned.truncate(MAX_PINNED);
        self.recent.truncate(MAX_RECENT);
        self
    }
}

#[derive(Default)]
pub struct Library {
    data: Mutex<Data>,
}

fn file() -> std::path::PathBuf {
    crate::settings::dir().0.join("library.json")
}

impl Library {
    pub fn load() -> Library {
        let data = std::fs::read_to_string(file())
            .ok()
            .and_then(|t| serde_json::from_str::<Data>(&t).ok())
            .unwrap_or_default()
            .clean();
        Library {
            data: Mutex::new(data),
        }
    }

    /// Change the lists and write them (atomically) before returning.
    fn edit<R>(&self, f: impl FnOnce(&mut Data) -> R) -> R {
        let mut d = self.data.lock().unwrap();
        let r = f(&mut d);
        let path = file();
        let tmp = path.with_extension("json.tmp");
        if let Ok(json) = serde_json::to_string_pretty(&*d) {
            if std::fs::create_dir_all(path.parent().unwrap_or(&path)).is_ok()
                && std::fs::write(&tmp, json).is_ok()
            {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
        r
    }

    pub fn clear_recent(&self) {
        self.edit(|d| d.recent.clear());
    }
}

/// Remember that `path` was opened from Buster, unless the user turned remembering off.
pub fn note_opened(state: &AppState, path: &str) {
    if state.settings.lock().unwrap().general.remember_searches {
        state.library.edit(|d| d.opened(path));
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    name: String,
    path: String,
    is_dir: bool,
    exists: bool,
}

#[derive(Serialize)]
pub struct LibraryReply {
    pinned: Vec<Item>,
    recent: Vec<Item>,
}

fn item(path: &str) -> Item {
    let meta = std::fs::symlink_metadata(path);
    Item {
        name: path
            .rsplit('\\')
            .find(|s| !s.is_empty())
            .unwrap_or(path)
            .to_string(),
        path: path.to_string(),
        is_dir: meta.as_ref().is_ok_and(|m| m.is_dir()),
        exists: meta.is_ok(),
    }
}

/// Pin the chosen results of the current search.
#[tauri::command(async)]
pub fn pin_selection(
    state: State<'_, AppState>,
    seq: u64,
    positions: Vec<u32>,
) -> Result<usize, String> {
    let paths = paths_of(&state, seq, &positions)?;
    Ok(state.library.edit(|d| d.pin(&paths)))
}

#[tauri::command(async)]
pub fn library_list(state: State<'_, AppState>) -> LibraryReply {
    let remember = state.settings.lock().unwrap().general.remember_searches;
    let d = state.library.data.lock().unwrap().clone();
    LibraryReply {
        pinned: d.pinned.iter().map(|p| item(p)).collect(),
        recent: if remember {
            d.recent.iter().map(|p| item(p)).collect()
        } else {
            Vec::new()
        },
    }
}

/// Open or show in Explorer entry `index` of the `pinned` or `recent` list.
#[tauri::command]
pub fn library_open(
    state: State<'_, AppState>,
    kind: String,
    index: usize,
    action: String,
) -> Result<(), String> {
    let path = {
        let d = state.library.data.lock().unwrap();
        let list = match kind.as_str() {
            "pinned" => &d.pinned,
            "recent" => &d.recent,
            _ => return Err("unknown list".into()),
        };
        list.get(index).cloned().ok_or("not in the list")?
    };
    std::fs::symlink_metadata(&path).map_err(|_| "That file no longer exists".to_string())?;
    let mut cmd = Command::new("explorer.exe");
    match action.as_str() {
        "open" => cmd.arg(&path),
        "reveal" => cmd.raw_arg(format!("/select,\"{path}\"")),
        _ => return Err("unknown action".into()),
    };
    cmd.spawn().map_err(|e| e.to_string())?;
    if action == "open" {
        note_opened(&state, &path);
    }
    Ok(())
}

#[tauri::command]
pub fn library_unpin(state: State<'_, AppState>, index: usize) {
    state.library.edit(|d| {
        if index < d.pinned.len() {
            d.pinned.remove(index);
        }
    });
}

#[tauri::command]
pub fn library_clear_recent(state: State<'_, AppState>) {
    state.library.clear_recent();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_dedupe_ignoring_case_and_stop_at_the_cap() {
        let mut d = Data::default();
        assert_eq!(
            d.pin(&["C:\\a.txt".into(), "c:\\A.TXT".into(), "C:\\b.txt".into()]),
            2
        );
        assert_eq!(d.pin(&["C:\\b.txt".into()]), 0);
        let many: Vec<String> = (0..150).map(|i| format!("C:\\f{i}.txt")).collect();
        d.pin(&many);
        assert_eq!(d.pinned.len(), MAX_PINNED);
        assert_eq!(
            d.pinned[0], "C:\\a.txt",
            "pinned keeps the order they were added"
        );
    }

    #[test]
    fn recent_moves_to_the_front_and_is_capped() {
        let mut d = Data::default();
        for i in 0..40 {
            d.opened(&format!("C:\\f{i}.txt"));
        }
        assert_eq!(d.recent.len(), MAX_RECENT);
        assert_eq!(d.recent[0], "C:\\f39.txt");
        d.opened("c:\\F20.TXT");
        assert_eq!(d.recent[0], "c:\\F20.TXT");
        assert_eq!(
            d.recent.iter().filter(|p| same(p, "C:\\f20.txt")).count(),
            1
        );
    }

    #[test]
    fn a_hand_edited_file_is_cleaned() {
        let d: Data = serde_json::from_str(r#"{"pinned":["C:\\ok.txt","not a path","D:\\x\ny"],"recent":["\\\\srv\\share","E:\\r.txt"],"extra":1}"#).unwrap();
        let d = d.clean();
        assert_eq!(d.pinned, vec!["C:\\ok.txt"]);
        assert_eq!(d.recent, vec!["E:\\r.txt"]);
        assert_eq!(item("C:\\no\\such\\thing.txt").name, "thing.txt");
        assert!(!item("C:\\no\\such\\thing.txt").exists);
    }
}
