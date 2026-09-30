//! User settings, stored as pretty JSON.
//! Location: `%APPDATA%\Buster\settings.json`, or next to `Buster.exe` when a `portable.flag` or `settings.json`
//! file already exists there (portable mode). Everything coming from the UI is validated before it is saved.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const THEMES: [&str; 3] = ["system", "light", "dark"];
const DENSITIES: [&str; 3] = ["compact", "comfortable", "spacious"];
const SORTS: [&str; 5] = ["none", "name", "path", "size", "modified"];
pub const DEFAULT_ACCENT: &str = "#4f46e5";
const MAX_TYPES: usize = 50;
const MAX_EXTS: usize = 50;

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

/// A file type the user defined: a name and a list of extensions, shown as a filter chip.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomType {
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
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
    pub drives: Drives,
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
            drives: Drives::default(),
        }
    }
}

fn simple_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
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
            let mut exts: Vec<String> = t
                .extensions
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
        self
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SettingsInfo {
    pub path: String,
    pub portable: bool,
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
    }
}

/// Load settings; a missing file gives defaults, a corrupt one is kept as `settings.json.bad` and replaced by defaults.
pub fn load() -> Settings {
    let path = dir().0.join("settings.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Settings::default();
    };
    match serde_json::from_str::<Settings>(&text) {
        Ok(s) => s.sanitize(),
        Err(_) => {
            let _ = std::fs::rename(&path, path.with_extension("json.bad"));
            Settings::default()
        }
    }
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
