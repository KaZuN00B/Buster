//! User settings, stored as pretty JSON.
//! Location: `%APPDATA%\Buster\settings.json`, or next to `Buster.exe` when a `portable.flag` or `settings.json`
//! file already exists there (portable mode). Everything coming from the UI is validated before it is saved.

use buster_core::ScopeRules;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const THEMES: [&str; 3] = ["system", "light", "dark"];
const DENSITIES: [&str; 3] = ["compact", "comfortable", "spacious"];
const SORTS: [&str; 6] = ["none", "name", "path", "size", "modified", "relevance"];
pub const DEFAULT_ACCENT: &str = "#4f46e5";
const MAX_TYPES: usize = 50;
const MAX_EXTS: usize = 50;
const MAX_ACTIONS: usize = 12;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Columns {
    pub path: bool,
    pub size: bool,
    pub modified: bool,
}

impl Default for Columns {
    fn default() -> Self {
        Columns {
            path: true,
            size: true,
            modified: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct SortPref {
    pub key: String,
    pub desc: bool,
}

impl Default for SortPref {
    fn default() -> Self {
        SortPref {
            key: "none".into(),
            desc: false,
        }
    }
}

/// Which drives Buster indexes. Fixed drives are on unless excluded by letter.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Drives {
    /// USB sticks, SD cards and other removable drives.
    pub removable: bool,
    /// Mapped network drives (slower, off by default).
    pub network: bool,
    /// Drive letters switched off, for example `["D"]`.
    pub excluded: Vec<String>,
}

impl Default for Drives {
    fn default() -> Self {
        Drives {
            removable: true,
            network: false,
            excluded: Vec::new(),
        }
    }
}

/// What gets indexed. Everything on every drive unless the user narrows it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Indexing {
    /// `all` or `folders` (only the folders in `include`).
    pub mode: String,
    pub include: Vec<String>,
    /// Folders never indexed.
    pub exclude: Vec<String>,
    /// Leave out Windows, Program Files and ProgramData.
    pub skip_system: bool,
    /// Leave out every AppData folder.
    pub skip_app_data: bool,
    /// Leave out `node_modules`, `.git`, `__pycache__` and `.cache` folders.
    pub skip_dev: bool,
    /// More folder or file names to leave out wherever they are (`target`, `.venv`, `Thumbs.db`), ignoring case.
    pub skip_names: Vec<String>,
}

impl Default for Indexing {
    fn default() -> Self {
        Indexing {
            mode: "all".into(),
            include: Vec::new(),
            exclude: Vec::new(),
            skip_system: false,
            skip_app_data: false,
            skip_dev: false,
            skip_names: Vec::new(),
        }
    }
}

/// Behaviour of the program itself.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct General {
    /// Start at sign-in (a scheduled task with the rights the index needs, so there is no prompt each time).
    pub start_with_windows: bool,
    /// When started at sign-in, stay in the tray instead of opening a window.
    pub start_minimized: bool,
    /// The close button hides the window to the tray; Buster keeps running and reopens instantly.
    pub close_to_tray: bool,
    /// Global shortcut; empty = none.
    pub hotkey: String,
    /// What the shortcut opens: `quick` (the small search bar) or `window` (the main window).
    pub hotkey_target: String,
    /// Show files and folders marked hidden or system.
    pub show_hidden: bool,
    /// Keep the searches you run (on this PC only) so they can be run again from the search box.
    pub remember_searches: bool,
    /// Keep Delete, Cut, Rename and Create shortcut in the Windows menu. Off: Buster never changes files from its results.
    pub native_changes: bool,
    /// Allow searching inside text files (`content:`): files are read from the disk while a search runs. Off by default.
    pub content_search: bool,
    /// Largest file a search inside files reads, in MB (1 to 64). Bigger files are skipped.
    pub content_max_mb: u32,
    /// More extensions to treat as text when searching inside files (`log`, `cfg`), without dots.
    pub content_exts: Vec<String>,
    /// Also search inside caches, package folders and system folders, which a search inside files leaves out by default.
    pub content_noise: bool,
}

impl Default for General {
    fn default() -> Self {
        General {
            start_with_windows: false,
            start_minimized: false,
            close_to_tray: false,
            hotkey: String::new(),
            hotkey_target: "quick".into(),
            show_hidden: true,
            remember_searches: true,
            native_changes: false,
            content_search: false,
            content_max_mb: 2,
            content_exts: Vec::new(),
            content_noise: false,
        }
    }
}

/// A search the user saved: everything is in the text, filters included (`report kind:pdf modified:7d`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedSearch {
    pub name: String,
    pub query: String,
}

impl Default for SavedSearch {
    fn default() -> Self {
        SavedSearch {
            name: String::new(),
            query: String::new(),
        }
    }
}

const MAX_HISTORY: usize = 30;
const MAX_SAVED: usize = 50;

/// Search text as kept in the history: no control characters, trimmed, at most 512 bytes.
fn clean_query(q: &str) -> Option<String> {
    let q: String = q.chars().filter(|c| !c.is_control()).collect();
    let q = q.trim();
    (!q.is_empty() && q.len() <= 512).then(|| q.to_string())
}

pub const HOTKEYS: [&str; 6] = [
    "",
    "Ctrl+Alt+Space",
    "Ctrl+Shift+Space",
    "Ctrl+Alt+F",
    "Ctrl+Shift+F",
    "Win+Shift+F",
];

/// An absolute Windows path (`D:\Projects`) without trailing backslash, or None if it does not look like one.
fn clean_path(p: &str) -> Option<String> {
    let p = p.trim().replace('/', "\\");
    let p = p.trim_end_matches('\\');
    let b = p.as_bytes();
    let ok = (2..=260).contains(&p.len())
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (p.len() == 2 || b[2] == b'\\')
        && !p
            .chars()
            .any(|c| c.is_control() || "<>\"|?*".contains(c) && c != '\\')
        && !p.split('\\').any(|c| c == "..");
    ok.then(|| format!("{}{}", b[0].to_ascii_uppercase() as char, &p[1..]))
}

/// A file type the user defined: a name and a list of extensions, shown as a filter chip.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomType {
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
}

/// A program the user can run on chosen results. `args` is a template: `{path}`, `{name}` and `{dir}` are filled in.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomAction {
    pub id: String,
    pub name: String,
    pub program: String,
    pub args: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub version: u32,
    /// system | light | dark
    pub theme: String,
    /// #rrggbb
    pub accent: String,
    /// compact | comfortable | spacious
    pub density: String,
    /// Thumbnail size in px (16..=320); 40 and below means the details list.
    pub thumb: u32,
    pub show_preview: bool,
    pub columns: Columns,
    pub sort: SortPref,
    /// Built-in filter chips the user hid (ids such as "photos").
    pub hidden_filters: Vec<String>,
    pub custom_types: Vec<CustomType>,
    pub actions: Vec<CustomAction>,
    /// `binary` (1 KB = 1024 bytes) or `decimal` (1 kB = 1000 bytes).
    pub size_units: String,
    /// `full` (date and time), `short` (date only) or `relative` ("3 days ago").
    pub date_style: String,
    /// Size of everything in the main window, in percent (80 to 200).
    pub ui_scale: u32,
    /// What a double click on a result does: `open` or `reveal` (show it in Explorer).
    pub double_click: String,
    pub drives: Drives,
    pub indexing: Indexing,
    pub general: General,
    /// The first-run setup was completed (or skipped).
    pub setup_done: bool,
    /// Searches that were run, newest first; empty unless `general.remember_searches`.
    pub history: Vec<String>,
    pub saved: Vec<SavedSearch>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: 1,
            theme: "system".into(),
            accent: DEFAULT_ACCENT.into(),
            density: "comfortable".into(),
            thumb: 20,
            show_preview: false,
            columns: Columns::default(),
            sort: SortPref::default(),
            hidden_filters: Vec::new(),
            custom_types: Vec::new(),
            actions: Vec::new(),
            size_units: "binary".into(),
            date_style: "full".into(),
            ui_scale: 100,
            double_click: "open".into(),
            drives: Drives::default(),
            indexing: Indexing::default(),
            general: General::default(),
            setup_done: false,
            history: Vec::new(),
            saved: Vec::new(),
        }
    }
}

fn simple_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Extensions as the engine wants them: no dots or stars, lower case, letters, digits and `_-+~`, at most 16 characters.
fn clean_exts(v: &[String]) -> Vec<String> {
    let mut exts: Vec<String> = v
        .iter()
        .map(|e| e.trim().trim_start_matches(['.', '*']).to_ascii_lowercase())
        .filter(|e| {
            !e.is_empty()
                && e.len() <= 16
                && e.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-+~".contains(c))
        })
        .collect();
    exts.sort();
    exts.dedup();
    exts.truncate(MAX_EXTS);
    exts
}

/// Names to leave out: no path separators or wildcard characters, at most 64 characters, no duplicates (ignoring case).
fn clean_names(v: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    v.iter()
        .map(|n| n.trim().to_string())
        .filter(|n| {
            !n.is_empty()
                && n.chars().count() <= 64
                && !n
                    .chars()
                    .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        })
        .filter(|n| seen.insert(n.to_lowercase()))
        .take(50)
        .collect()
}

impl Settings {
    /// Clamp and clean every field; anything invalid falls back to its default. Never fails.
    pub fn sanitize(mut self) -> Settings {
        let d = Settings::default();
        self.version = 1;
        if !THEMES.contains(&self.theme.as_str()) {
            self.theme = d.theme;
        }
        let a = self.accent.trim();
        self.accent = if a.len() == 7
            && a.starts_with('#')
            && a[1..].chars().all(|c| c.is_ascii_hexdigit())
        {
            a.to_ascii_lowercase()
        } else {
            d.accent
        };
        if !DENSITIES.contains(&self.density.as_str()) {
            self.density = d.density;
        }
        self.thumb = self.thumb.clamp(16, 320);
        if !SORTS.contains(&self.sort.key.as_str()) {
            self.sort = SortPref::default();
        }
        self.hidden_filters.retain(|f| simple_id(f));
        self.hidden_filters.sort();
        self.hidden_filters.dedup();
        self.hidden_filters.truncate(30);

        let mut seen = std::collections::HashSet::new();
        let mut types = Vec::new();
        for (n, mut t) in self.custom_types.drain(..).enumerate() {
            t.name = t.name.trim().chars().take(40).collect();
            if t.name.is_empty() {
                continue;
            }
            if !simple_id(&t.id) || !seen.insert(t.id.clone()) {
                t.id = format!("t{}", n + 1);
                while !seen.insert(t.id.clone()) {
                    t.id.push('x');
                }
            }
            let exts = clean_exts(&t.extensions);
            if exts.is_empty() {
                continue;
            }
            t.extensions = exts;
            types.push(t);
            if types.len() == MAX_TYPES {
                break;
            }
        }
        self.custom_types = types;
        if !["binary", "decimal"].contains(&self.size_units.as_str()) {
            self.size_units = d.size_units.clone();
        }
        if !["full", "short", "relative"].contains(&self.date_style.as_str()) {
            self.date_style = d.date_style.clone();
        }
        self.ui_scale = self.ui_scale.clamp(80, 200);
        if !["open", "reveal"].contains(&self.double_click.as_str()) {
            self.double_click = d.double_click.clone();
        }
        self.indexing.skip_names = clean_names(&self.indexing.skip_names);
        self.general.content_max_mb = self.general.content_max_mb.clamp(1, 64);
        self.general.content_exts = clean_exts(&self.general.content_exts);
        let line = |s: &str, max: usize| -> String {
            let s: String = s.chars().filter(|c| !c.is_control()).take(max).collect();
            s.trim().to_string()
        };
        let mut seen = std::collections::HashSet::new();
        let mut actions = Vec::new();
        for (n, mut a) in std::mem::take(&mut self.actions).into_iter().enumerate() {
            a.name = line(&a.name, 40);
            a.program = line(&a.program, 260).trim_matches('"').trim().to_string();
            if a.name.is_empty() || a.program.is_empty() {
                continue;
            }
            a.args = line(&a.args, 500);
            if a.args.is_empty() {
                a.args = "{path}".into();
            }
            if !simple_id(&a.id) || !seen.insert(a.id.clone()) {
                a.id = format!("a{}", n + 1);
                while !seen.insert(a.id.clone()) {
                    a.id.push('x');
                }
            }
            actions.push(a);
            if actions.len() == MAX_ACTIONS {
                break;
            }
        }
        self.actions = actions;
        let mut letters: Vec<String> = self
            .drives
            .excluded
            .iter()
            .filter_map(|d| {
                let d = d.trim().trim_end_matches(':').to_ascii_uppercase();
                (d.len() == 1 && d.chars().all(|c| c.is_ascii_uppercase())).then_some(d)
            })
            .collect();
        letters.sort();
        letters.dedup();
        self.drives.excluded = letters;

        let clean_list = |v: &[String]| {
            let mut out: Vec<String> = v.iter().filter_map(|p| clean_path(p)).collect();
            out.sort_by_key(|p| p.to_ascii_lowercase());
            out.dedup_by_key(|p| p.to_ascii_lowercase());
            out.truncate(100);
            out
        };
        self.indexing.include = clean_list(&self.indexing.include);
        self.indexing.exclude = clean_list(&self.indexing.exclude);
        if self.indexing.mode != "folders" || self.indexing.include.is_empty() {
            self.indexing.mode = "all".into();
        }
        if self.general.hotkey_target != "window" {
            self.general.hotkey_target = "quick".into();
        }
        if !HOTKEYS.contains(&self.general.hotkey.as_str()) {
            self.general.hotkey = String::new();
        }
        let mut seen = std::collections::HashSet::new();
        self.history = if self.general.remember_searches {
            self.history
                .iter()
                .filter_map(|q| clean_query(q))
                .filter(|q| seen.insert(q.clone()))
                .take(MAX_HISTORY)
                .collect()
        } else {
            Vec::new()
        };
        let mut seen = std::collections::HashSet::new();
        self.saved = self
            .saved
            .iter()
            .filter_map(|s| {
                let query = clean_query(&s.query)?;
                let name: String = s
                    .name
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(60)
                    .collect();
                let name = name.trim();
                Some(SavedSearch {
                    name: if name.is_empty() {
                        query.chars().take(40).collect()
                    } else {
                        name.to_string()
                    },
                    query,
                })
            })
            .filter(|s| seen.insert(s.query.clone()))
            .take(MAX_SAVED)
            .collect();
        self
    }
}

impl Settings {
    /// The folder rules the engine applies. "Everything" mode with nothing excluded gives the default (no filtering).
    pub fn scope_rules(&self) -> ScopeRules {
        let i = &self.indexing;
        let mut skip_names: Vec<String> = Vec::new();
        if i.skip_dev {
            skip_names.extend(["node_modules", ".git", "__pycache__", ".cache"].map(String::from));
        }
        if i.skip_app_data {
            skip_names.push("appdata".into());
        }
        skip_names.extend(i.skip_names.iter().cloned());
        ScopeRules {
            include: if i.mode == "folders" {
                i.include.clone()
            } else {
                Vec::new()
            },
            exclude: i.exclude.clone(),
            skip_names,
            skip_root_names: if i.skip_system {
                [
                    "windows",
                    "program files",
                    "program files (x86)",
                    "programdata",
                ]
                .map(String::from)
                .to_vec()
            } else {
                Vec::new()
            },
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SettingsInfo {
    pub path: String,
    pub portable: bool,
    /// Where the saved index lives.
    pub cache: String,
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(|p| p.to_path_buf())
}

/// Folder holding `settings.json`, and whether it is the portable (next to the exe) location.
pub fn dir() -> (PathBuf, bool) {
    if let Some(d) = exe_dir() {
        if d.join("portable.flag").exists() || d.join("settings.json").exists() {
            return (d, true);
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    (base.join("Buster"), false)
}

pub fn info() -> SettingsInfo {
    let (d, portable) = dir();
    SettingsInfo {
        path: d.join("settings.json").to_string_lossy().into_owned(),
        portable,
        cache: cache_path().to_string_lossy().into_owned(),
    }
}

/// Load settings; a missing file gives defaults, a corrupt one is kept as `settings.json.bad` and replaced by defaults.
/// A settings file from before the first-run setup existed counts as already set up.
pub fn load() -> Settings {
    let path = dir().0.join("settings.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Settings::default();
    };
    let parsed = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| {
            let had_setup_key = v.get("setupDone").is_some();
            serde_json::from_value::<Settings>(v)
                .ok()
                .map(|s| (s, had_setup_key))
        });
    match parsed {
        Some((mut s, had_key)) => {
            if !had_key {
                s.setup_done = true;
            }
            s.sanitize()
        }
        None => {
            let _ = std::fs::rename(&path, path.with_extension("json.bad"));
            Settings::default()
        }
    }
}

/// Where the saved index lives: next to the program in portable mode, otherwise in the local (non-roaming) app data.
pub fn cache_path() -> PathBuf {
    let (d, portable) = dir();
    if portable {
        return d.join("index.bin");
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Buster").join("index.bin")
}

/// Write atomically (temp file, then rename) so a crash never leaves half a settings file.
pub fn save(s: &Settings) -> Result<(), String> {
    let (d, _) = dir();
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let path = d.join("settings.json");
    let tmp = d.join("settings.json.tmp");
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_survive_round_trip() {
        let d = Settings::default();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back.sanitize(), d);
    }

    #[test]
    fn partial_and_unknown_json_fills_defaults() {
        let s: Settings = serde_json::from_str(r##"{"theme":"dark","futureField":1}"##).unwrap();
        let s = s.sanitize();
        assert_eq!(s.theme, "dark");
        assert_eq!(s.accent, DEFAULT_ACCENT);
        assert_eq!(s.density, "comfortable");
    }

    #[test]
    fn sanitize_rejects_bad_values() {
        let mut s = Settings {
            theme: "neon".into(),
            accent: "red".into(),
            density: "x".into(),
            thumb: 9999,
            ..Default::default()
        };
        s.sort.key = "evil".into();
        s.hidden_filters = vec!["photos".into(), "../x".into(), "photos".into()];
        let s = s.sanitize();
        assert_eq!(
            (
                s.theme.as_str(),
                s.accent.as_str(),
                s.density.as_str(),
                s.thumb
            ),
            ("system", DEFAULT_ACCENT, "comfortable", 320)
        );
        assert_eq!(s.sort.key, "none");
        assert_eq!(s.hidden_filters, vec!["photos"]);
    }

    #[test]
    fn indexing_paths_modes_and_rules() {
        let mut s = Settings::default();
        s.indexing.mode = "folders".into();
        s.indexing.include = vec![
            "d:/Projects/".into(),
            "D:\\projects".into(),
            "..\\x".into(),
            "C:\\a\\..\\b".into(),
            "relative".into(),
            "E:\\ok folder".into(),
        ];
        s.indexing.exclude = vec!["c:\\Users\\me\\Downloads\\".into(), "bad|name".into()];
        s.indexing.skip_dev = true;
        s.indexing.skip_system = true;
        let s = s.sanitize();
        assert_eq!(
            s.indexing.include,
            vec!["D:\\Projects", "E:\\ok folder"],
            "cleaned, deduplicated case-insensitively (first spelling wins), junk dropped"
        );
        assert_eq!(s.indexing.exclude, vec!["C:\\Users\\me\\Downloads"]);
        let r = s.scope_rules();
        assert_eq!(r.include.len(), 2);
        assert!(
            r.skip_names.contains(&"node_modules".to_string())
                && r.skip_root_names.contains(&"windows".to_string())
        );
        // "folders" with nothing to include falls back to everything; defaults give no rules at all
        let mut e = Settings::default();
        e.indexing.mode = "folders".into();
        assert_eq!(e.sanitize().indexing.mode, "all");
        assert!(Settings::default().scope_rules().is_default());
    }

    #[test]
    fn hotkeys_are_limited_to_known_shortcuts() {
        let mut s = Settings::default();
        s.general.hotkey = "Ctrl+Alt+Space".into();
        assert_eq!(s.clone().sanitize().general.hotkey, "Ctrl+Alt+Space");
        s.general.hotkey = "Ctrl+Alt+Delete; calc".into();
        assert_eq!(s.sanitize().general.hotkey, "");
    }

    #[test]
    fn history_and_saved_searches_are_cleaned_and_capped() {
        let mut s = Settings::default();
        s.history = vec![
            "  report kind:pdf ".into(),
            "report kind:pdf".into(),
            "".into(),
            "bad\u{7}text".into(),
            "x".repeat(600),
        ];
        s.history.extend((0..60).map(|i| format!("q{i}")));
        s.saved = vec![
            SavedSearch {
                name: "  ".into(),
                query: "invoices kind:pdf modified:thisyear".into(),
            },
            SavedSearch {
                name: "dup".into(),
                query: "invoices kind:pdf modified:thisyear".into(),
            },
            SavedSearch {
                name: "y".repeat(100),
                query: "photos".into(),
            },
            SavedSearch {
                name: "empty".into(),
                query: " ".into(),
            },
        ];
        let s = s.sanitize();
        assert_eq!(s.history[0], "report kind:pdf", "trimmed and deduplicated");
        assert_eq!(s.history[1], "badtext", "control characters dropped");
        assert_eq!(s.history.len(), 30, "capped");
        assert!(s.history.iter().all(|q| q.len() <= 512));
        assert_eq!(s.saved.len(), 2, "duplicates and empty searches dropped");
        assert_eq!(
            s.saved[0].name, "invoices kind:pdf modified:thisyear",
            "name defaults to the text"
        );
        assert_eq!(s.saved[1].name.chars().count(), 60);
        // switching memory off forgets the history, but saved searches are the user's own choice
        let mut off = s.clone();
        off.general.remember_searches = false;
        let off = off.sanitize();
        assert!(off.history.is_empty());
        assert_eq!(off.saved.len(), 2);
    }

    #[test]
    fn drive_letters_are_normalised() {
        let mut s = Settings::default();
        s.drives.excluded = vec![
            "e:".into(),
            " D ".into(),
            "E".into(),
            "CC".into(),
            "1".into(),
            "".into(),
        ];
        assert_eq!(s.sanitize().drives.excluded, vec!["D", "E"]);
        assert!(Settings::default().drives.removable && !Settings::default().drives.network);
    }

    #[test]
    fn display_and_content_options_are_cleaned() {
        let mut s = Settings {
            size_units: "pounds".into(),
            date_style: "".into(),
            ui_scale: 500,
            double_click: "explode".into(),
            ..Default::default()
        };
        s.general.content_max_mb = 0;
        s.general.content_exts = vec![
            " .LOG ".into(),
            "*.cfg".into(),
            "cfg".into(),
            "bad ext".into(),
            String::new(),
        ];
        s.indexing.skip_names = vec![
            " target ".into(),
            "TARGET".into(),
            r"a\b".into(),
            "x*".into(),
            ".venv".into(),
            String::new(),
        ];
        let s = s.sanitize();
        assert_eq!(
            (
                s.size_units.as_str(),
                s.date_style.as_str(),
                s.ui_scale,
                s.double_click.as_str()
            ),
            ("binary", "full", 200, "open")
        );
        assert_eq!(s.general.content_max_mb, 1);
        assert_eq!(s.general.content_exts, ["cfg", "log"]);
        assert_eq!(s.indexing.skip_names, ["target", ".venv"]);
        let mut big = Settings::default();
        big.general.content_max_mb = 5000;
        big.ui_scale = 10;
        let big = big.sanitize();
        assert_eq!((big.general.content_max_mb, big.ui_scale), (64, 80));
        let mut r = Settings::default();
        r.indexing.skip_names = vec!["target".into()];
        assert!(
            r.sanitize()
                .scope_rules()
                .skip_names
                .contains(&"target".to_string()),
            "the rules carry the names"
        );
    }

    #[test]
    fn actions_are_cleaned() {
        let act = |id: &str, name: &str, program: &str, args: &str| CustomAction {
            id: id.into(),
            name: name.into(),
            program: program.into(),
            args: args.into(),
        };
        let s = Settings {
            actions: vec![
                act("a", " Open in VS Code ", r#""C:\Tools\code.cmd""#, ""),
                act("a", "Same id", "notepad", "{path}\u{7}"),
                act("x", "", "notepad", "{path}"),
                act("y", "No program", "  ", "{path}"),
            ],
            ..Default::default()
        }
        .sanitize();
        assert_eq!(s.actions.len(), 2);
        assert_eq!(s.actions[0].name, "Open in VS Code");
        assert_eq!(s.actions[0].program, r"C:\Tools\code.cmd");
        assert_eq!(s.actions[0].args, "{path}", "empty arguments mean the file");
        assert_eq!(
            s.actions[1].args, "{path}",
            "control characters are dropped"
        );
        assert_ne!(s.actions[0].id, s.actions[1].id);
        let many = Settings {
            actions: (0..40)
                .map(|i| act("", &format!("n{i}"), "p", ""))
                .collect(),
            ..Default::default()
        }
        .sanitize();
        assert_eq!(many.actions.len(), MAX_ACTIONS);
    }

    #[test]
    fn custom_types_are_cleaned() {
        let s = Settings {
            custom_types: vec![
                CustomType {
                    id: "".into(),
                    name: "  Ebooks ".into(),
                    extensions: vec![
                        ".EPUB".into(),
                        "*.mobi".into(),
                        "epub".into(),
                        "bad ext".into(),
                    ],
                },
                CustomType {
                    id: "a".into(),
                    name: "".into(),
                    extensions: vec!["x".into()],
                },
                CustomType {
                    id: "b".into(),
                    name: "Empty".into(),
                    extensions: vec!["!!".into()],
                },
                CustomType {
                    id: "t1".into(),
                    name: "Dup id".into(),
                    extensions: vec!["rs".into()],
                },
            ],
            ..Default::default()
        }
        .sanitize();
        assert_eq!(s.custom_types.len(), 2);
        assert_eq!(s.custom_types[0].name, "Ebooks");
        assert_eq!(s.custom_types[0].extensions, vec!["epub", "mobi"]);
        assert_ne!(s.custom_types[0].id, s.custom_types[1].id);
    }
}
