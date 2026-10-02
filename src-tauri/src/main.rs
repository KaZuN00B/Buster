#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod autostart;
mod changes;
mod library;
mod menu;
mod quick;
mod service;
mod settings;
mod thumb;

use buster_core::DupOpts;
use buster_engine::{
    count_matches, facets_of, filetime_to_unix_ms, DriveConfig, Engine, EngineOptions, Filters,
    Row, Session, SortKey, Status, VolumeInfo,
};
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};

const MAX_QUERY: usize = 512;
const MAX_PAGE: usize = 500;

struct AppState {
    engine: Arc<Engine>,
    seq: Arc<AtomicU64>,
    pool: Arc<thumb::Pool>,
    session: Mutex<Option<(u64, Session)>>,
    settings: Mutex<settings::Settings>,
    dups: Mutex<Option<DupSession>>,
    quick: quick::Quick,
    library: library::Library,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchReply {
    seq: u64,
    rows: Vec<Row>,
    /// Matches known so far; exact when `complete`. The exact total otherwise arrives as a `search-count` event.
    known: usize,
    complete: bool,
    elapsed_ms: f64,
    /// The search text could not be used as typed; there are no rows.
    problem: Option<String>,
}

/// Where a search inside files is, pushed while it runs.
#[derive(Serialize, Clone)]
struct ContentEvent {
    seq: u64,
    #[serde(flatten)]
    progress: buster_engine::Progress,
}

/// Texts to look for inside files: trimmed, no control characters, at most 5 of at most 200 bytes.
fn clean_content(texts: &[String]) -> Vec<String> {
    texts
        .iter()
        .map(|t| t.chars().filter(|c| !c.is_control()).collect::<String>())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty() && t.len() <= 200)
        .take(5)
        .collect()
}

#[derive(Serialize, Clone)]
struct CountEvent {
    seq: u64,
    total: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    name: &'static str,
    version: &'static str,
    elevated: bool,
}

fn validate_query(q: &str) -> Result<(), String> {
    if q.len() > MAX_QUERY {
        return Err(format!("query longer than {MAX_QUERY} bytes"));
    }
    if q.chars()
        .any(|c| c == '\0' || (c.is_control() && c != '\t'))
    {
        return Err("query contains control characters".into());
    }
    Ok(())
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        name: "Buster",
        version: env!("CARGO_PKG_VERSION"),
        elevated: buster_ntfs::is_elevated(),
    }
}

#[tauri::command]
fn get_status(state: State<'_, AppState>) -> Status {
    state.engine.status()
}

#[tauri::command(async)]
fn search(
    app: AppHandle,
    state: State<'_, AppState>,
    query: String,
    filters: Filters,
    sort: SortKey,
    desc: bool,
    limit: u32,
) -> Result<SearchReply, String> {
    validate_query(&query)?;
    if filters.exts.len() > 200 || filters.exts.iter().any(|e| e.len() > 16) {
        return Err("too many or too long extensions".into());
    }
    let gen = state.engine.generation().ok_or("Index is not ready yet")?;
    let seq = state.seq.fetch_add(1, Ordering::SeqCst) + 1;
    let t = std::time::Instant::now();
    let limit = (limit as usize).clamp(1, MAX_PAGE);
    let content_options = {
        let g = &state.settings.lock().unwrap().general;
        buster_engine::ContentOptions {
            max_bytes: u64::from(g.content_max_mb) * 1024 * 1024,
            extra_exts: g.content_exts.clone(),
            noise: g.content_noise,
        }
    };
    let filters = Filters {
        content: clean_content(&filters.content),
        content_options,
        ..filters
    };
    if !filters.content.is_empty() && !state.settings.lock().unwrap().general.content_search {
        return Ok(SearchReply {
            seq,
            rows: Vec::new(),
            known: 0,
            complete: true,
            elapsed_ms: 0.0,
            problem: Some("searching inside files is off. Turn it on in Settings, General".into()),
        });
    }
    let mut s = Session::new(gen, &query, &filters, sort, desc, limit);
    let rows = s.rows(0, limit);
    let (known, complete) = s.known();
    let problem = s.problem();
    let elapsed_ms = t.elapsed().as_secs_f64() * 1e3;
    if let Some(job) = s.content_job() {
        // files are being read: report progress until it ends or a newer search replaces this one
        let (handle, newest) = (app.clone(), state.seq.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let progress = job.progress();
            if newest.load(Ordering::SeqCst) != seq {
                break;
            }
            let _ = handle.emit("content-progress", ContentEvent { seq, progress });
            if progress.finished {
                let _ = handle.emit(
                    "search-count",
                    CountEvent {
                        seq,
                        total: progress.matches,
                    },
                );
                break;
            }
        });
    } else if !complete {
        // Exact total is computed off the request path and pushed when ready (skipped if a newer search superseded this one).
        let job = s.count_job();
        let handle = app.clone();
        std::thread::spawn(move || {
            let total = job();
            let _ = handle.emit("search-count", CountEvent { seq, total });
        });
    }
    *state.session.lock().unwrap() = Some((seq, s));
    Ok(SearchReply {
        seq,
        rows,
        known,
        complete,
        elapsed_ms,
        problem,
    })
}

#[derive(serde::Deserialize)]
struct Variant {
    query: String,
    filters: Filters,
}

/// Stop reading files for the current "search inside files"; what was found so far stays.
#[tauri::command]
fn stop_content(state: State<'_, AppState>) {
    if let Some((_, s)) = state.session.lock().unwrap().as_ref() {
        if let Some(job) = s.content_job() {
            job.cancel();
        }
    }
}

/// How many files each of a few queries would match, without touching the current search. The UI uses it to say
/// what would help when a search finds nothing.
#[tauri::command(async)]
fn probe(state: State<'_, AppState>, variants: Vec<Variant>) -> Result<Vec<usize>, String> {
    if variants.len() > 16 {
        return Err("too many variants".into());
    }
    let gen = state.engine.generation().ok_or("Index is not ready yet")?;
    variants
        .iter()
        .map(|v| {
            validate_query(&v.query)?;
            if v.filters.exts.len() > 200 || v.filters.exts.iter().any(|e| e.len() > 16) {
                return Err("too many or too long extensions".into());
            }
            Ok(count_matches(&gen, &v.query, &v.filters))
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FacetsDto {
    total: usize,
    folders: Vec<(String, usize)>,
    kinds: Vec<(u8, usize)>,
    years: Vec<(i32, usize)>,
}

/// Where the matches of a search are, what they are and when they changed, for narrowing it down.
#[tauri::command(async)]
fn facets(
    state: State<'_, AppState>,
    query: String,
    filters: Filters,
) -> Result<FacetsDto, String> {
    validate_query(&query)?;
    if filters.exts.len() > 200 || filters.exts.iter().any(|e| e.len() > 16) {
        return Err("too many or too long extensions".into());
    }
    let gen = state.engine.generation().ok_or("Index is not ready yet")?;
    let f = facets_of(&gen, &query, &filters);
    Ok(FacetsDto {
        total: f.total,
        folders: f.folders,
        kinds: f.kinds,
        years: f.years,
    })
}

/// Paths of the chosen rows of the current search, taken from the backend session (never from the page).
fn paths_of(state: &AppState, seq: u64, positions: &[u32]) -> Result<Vec<String>, String> {
    Ok(items_of(state, seq, positions)?
        .into_iter()
        .map(|(p, _)| p)
        .collect())
}

/// Like `paths_of`, with the line where a search inside files found its text (None for other searches).
fn items_of(
    state: &AppState,
    seq: u64,
    positions: &[u32],
) -> Result<Vec<(String, Option<u32>)>, String> {
    if positions.is_empty() || positions.len() > 5000 {
        return Err("choose between 1 and 5000 items".into());
    }
    let mut pos: Vec<u32> = positions.to_vec();
    pos.sort_unstable();
    pos.dedup();
    let mut g = state.session.lock().unwrap();
    let Some((s, sess)) = g.as_mut().filter(|(s, _)| *s == seq) else {
        return Err("stale".into());
    };
    let _ = s;
    Ok(pos
        .iter()
        .filter_map(|&p| {
            let path = sess.path_at(p as usize)?;
            Some((path, sess.line_at(p as usize)))
        })
        .collect())
}

/// Copy the chosen results: `files` puts the files themselves on the clipboard (paste into Explorer, mail, chat),
/// `paths` and `names` put text. Returns how many were copied.
#[tauri::command(async)]
fn copy_selection(
    state: State<'_, AppState>,
    seq: u64,
    positions: Vec<u32>,
    kind: String,
) -> Result<usize, String> {
    let paths = paths_of(&state, seq, &positions)?;
    match kind.as_str() {
        "files" => {
            let alive: Vec<String> = paths
                .into_iter()
                .filter(|p| std::fs::symlink_metadata(p).is_ok())
                .collect();
            if alive.is_empty() {
                return Err("Those files no longer exist".into());
            }
            buster_thumb::copy_files(&alive)?;
            Ok(alive.len())
        }
        "paths" => {
            buster_thumb::copy_text(&paths.join("\r\n"))?;
            Ok(paths.len())
        }
        "names" => {
            let names: Vec<&str> = paths
                .iter()
                .map(|p| p.rsplit('\\').next().unwrap_or(p))
                .collect();
            buster_thumb::copy_text(&names.join("\r\n"))?;
            Ok(names.len())
        }
        _ => Err("unknown copy kind".into()),
    }
}

const EXPORT_MAX: usize = 200_000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportReply {
    count: usize,
    /// There were more matches than the export limit.
    truncated: bool,
    /// Where the file was saved (target `file`); None if the user cancelled the dialog.
    file: Option<String>,
}

const KIND_LABELS: [&str; 12] = [
    "Other",
    "Folder",
    "Image",
    "Video",
    "Audio",
    "PDF",
    "Word",
    "Excel",
    "PowerPoint",
    "Text",
    "Archive",
    "App",
];

/// Unix milliseconds as `2026-10-01 12:30:05` (UTC), without a date library.
fn utc_text(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let secs = ms / 1000;
    let z = secs.div_euclid(86_400) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let t = secs.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        t / 3600,
        t % 3600 / 60,
        t % 60
    )
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Every result of the current search (up to 200,000) as a list of paths or as CSV (name, path, size, modified, type),
/// copied to the clipboard or saved to a file the user picks.
#[tauri::command(async)]
fn export_results(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    seq: u64,
    format: String,
    target: String,
) -> Result<ExportReply, String> {
    let (rows, truncated) = {
        let mut g = state.session.lock().unwrap();
        match g.as_mut() {
            Some((s, sess)) if *s == seq => sess.all_rows(EXPORT_MAX),
            _ => return Err("stale".into()),
        }
    };
    let text = match format.as_str() {
        "paths" => rows
            .iter()
            .map(|r| r.path.as_str())
            .collect::<Vec<_>>()
            .join("\r\n"),
        "csv" => {
            let mut out = String::from("Name,Path,Size,Modified (UTC),Type\r\n");
            for r in &rows {
                out.push_str(&format!(
                    "{},{},{},{},{}\r\n",
                    csv_field(&r.name),
                    csv_field(&r.path),
                    if r.is_dir {
                        String::new()
                    } else {
                        r.size.to_string()
                    },
                    utc_text(r.modified),
                    KIND_LABELS.get(r.kind as usize).copied().unwrap_or("Other"),
                ));
            }
            out
        }
        _ => return Err("unknown format".into()),
    };
    let count = rows.len();
    match target.as_str() {
        "clipboard" => {
            buster_thumb::copy_text(&text)?;
            Ok(ExportReply {
                count,
                truncated,
                file: None,
            })
        }
        "file" => {
            let (name, ext) = if format == "csv" {
                ("Buster results.csv", "csv")
            } else {
                ("Buster results.txt", "txt")
            };
            let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
            let Some(path) = buster_thumb::pick_save(owner, "Save the results", name, ext) else {
                return Ok(ExportReply {
                    count: 0,
                    truncated,
                    file: None,
                });
            };
            // a byte order mark lets Excel read the UTF-8 names correctly
            let mut bytes = if format == "csv" {
                vec![0xEF, 0xBB, 0xBF]
            } else {
                Vec::new()
            };
            bytes.extend(text.as_bytes());
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
            Ok(ExportReply {
                count,
                truncated,
                file: Some(path),
            })
        }
        _ => Err("unknown target".into()),
    }
}

#[tauri::command(async)]
fn search_page(
    state: State<'_, AppState>,
    seq: u64,
    offset: u32,
    limit: u32,
) -> Result<Vec<Row>, String> {
    let mut g = state.session.lock().unwrap();
    match g.as_mut() {
        Some((s, sess)) if *s == seq => {
            Ok(sess.rows(offset as usize, (limit as usize).min(MAX_PAGE)))
        }
        _ => Err("stale".into()),
    }
}

fn path_for(state: &AppState, seq: u64, pos: u32) -> Result<String, String> {
    let mut g = state.session.lock().unwrap();
    let path = match g.as_mut() {
        Some((s, sess)) if *s == seq => sess.path_at(pos as usize).ok_or("row not found")?,
        _ => return Err("stale".into()),
    };
    std::fs::symlink_metadata(&path).map_err(|_| "That file no longer exists".to_string())?;
    Ok(path)
}

/// The Windows (Explorer) context menu for the chosen results, at the mouse position. Paths come from the backend session.
#[tauri::command(async)]
fn shell_menu(
    state: State<'_, AppState>,
    seq: u64,
    positions: Vec<u32>,
    extended: bool,
) -> Result<(), String> {
    let paths: Vec<String> = paths_of(&state, seq, &positions)?
        .into_iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok())
        .collect();
    if paths.is_empty() {
        return Err("That file no longer exists".into());
    }
    let allow = state.settings.lock().unwrap().general.native_changes;
    buster_thumb::show_shell_menu(&paths, extended, allow)
}

/// Drag the chosen results out of the window into another program or folder. Runs the shell's drag loop on the main
/// thread (OLE needs it) and returns when the mouse button is released. Moving is only offered when the user allowed
/// changes to files; copy and link always are.
#[tauri::command(async)]
fn drag_out(
    app: AppHandle,
    state: State<'_, AppState>,
    seq: u64,
    positions: Vec<u32>,
) -> Result<bool, String> {
    let paths: Vec<String> = paths_of(&state, seq, &positions)?
        .into_iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok())
        .collect();
    if paths.is_empty() {
        return Err("That file no longer exists".into());
    }
    let allow_move = state.settings.lock().unwrap().general.native_changes;
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(buster_thumb::drag_files(&paths, allow_move));
    })
    .map_err(|e| e.to_string())?;
    rx.recv()
        .map_err(|_| "the drag ended unexpectedly".to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TextPreview {
    text: String,
    truncated: bool,
}

/// The start of the chosen file as text, for the preview pane. None for folders, for files that do not look like text
/// and for files that are not on this PC (reading a cloud placeholder would download it).
#[tauri::command(async)]
fn preview_text(
    state: State<'_, AppState>,
    seq: u64,
    pos: u32,
) -> Result<Option<TextPreview>, String> {
    use std::os::windows::fs::MetadataExt;
    let path = path_for(&state, seq, pos)?;
    let Ok(md) = std::fs::metadata(&path) else {
        return Ok(None);
    };
    if md.is_dir() || md.file_attributes() & buster_engine::NOT_LOCAL != 0 {
        return Ok(None);
    }
    Ok(
        buster_engine::read_preview(&path, buster_engine::PREVIEW_BYTES)
            .map(|(text, truncated)| TextPreview { text, truncated }),
    )
}

/// Show the item in Explorer. The path always comes from the backend session, never from the frontend.
#[tauri::command]
fn reveal(state: State<'_, AppState>, seq: u64, pos: u32) -> Result<(), String> {
    let path = path_for(&state, seq, pos)?;
    Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{path}\""))
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Open with the default application.
#[tauri::command]
fn open_item(state: State<'_, AppState>, seq: u64, pos: u32) -> Result<(), String> {
    let path = path_for(&state, seq, pos)?;
    Command::new("explorer.exe")
        .arg(&path)
        .spawn()
        .map_err(|e| e.to_string())?;
    library::note_opened(&state, &path);
    Ok(())
}

#[derive(Serialize)]
struct ExtDto {
    ext: String,
    count: u64,
    bytes: u64,
}

/// File-type catalog: every extension in the index with file count and total size (top 3000 by count).
#[tauri::command(async)]
fn extension_stats(state: State<'_, AppState>) -> Vec<ExtDto> {
    state
        .engine
        .extension_stats()
        .into_iter()
        .take(3000)
        .map(|e| ExtDto {
            ext: e.ext,
            count: e.count,
            bytes: e.bytes,
        })
        .collect()
}

fn drive_config(s: &settings::Settings) -> DriveConfig {
    DriveConfig {
        removable: s.drives.removable,
        network: s.drives.network,
        excluded: s
            .drives
            .excluded
            .iter()
            .filter_map(|d| d.bytes().next())
            .collect(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DriveDto {
    letter: String,
    label: String,
    fs: String,
    kind: String,
}

/// Drives that are plugged in right now, for the setup screen (the engine is not running yet on first start).
#[tauri::command(async)]
fn list_drives() -> Vec<DriveDto> {
    buster_walk::drives()
        .into_iter()
        .map(|d| DriveDto {
            letter: format!("{}:", d.letter as char),
            label: d.label,
            fs: d.fs,
            kind: match d.kind {
                buster_walk::DriveKind::Fixed => "fixed",
                buster_walk::DriveKind::Removable => "removable",
                buster_walk::DriveKind::Remote => "network",
            }
            .into(),
        })
        .collect()
}

/// Documents, Desktop, Downloads, ... for one-click adding in the setup screen.
#[tauri::command(async)]
fn known_folders() -> Vec<(String, String)> {
    buster_thumb::known_folders()
}

/// Native "choose a folder" dialog. The UI gets a path back only because the user picked it.
#[tauri::command(async)]
fn pick_folder(window: tauri::WebviewWindow, title: String) -> Option<String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    buster_thumb::pick_folder(owner, &title.chars().take(80).collect::<String>())
}

/// First-run setup finished (or skipped): save the choices and start indexing.
#[tauri::command]
fn finish_setup(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: settings::Settings,
) -> Result<settings::Settings, String> {
    let mut clean = settings;
    clean.setup_done = true;
    let clean = clean.sanitize();
    settings::save(&clean)?;
    *state.settings.lock().unwrap() = clean.clone();
    state
        .engine
        .begin(drive_config(&clean), clean.scope_rules());
    let _ = register_hotkey(&app, &clean.general.hotkey);
    apply_zoom(&app, clean.ui_scale);
    let _ = app.emit("settings-changed", &clean);
    Ok(clean)
}

/// Scale the main window's content (Settings, View, Size of the text and buttons).
fn apply_zoom(app: &AppHandle, percent: u32) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_zoom(f64::from(percent) / 100.0);
    }
}

/// Create or remove the sign-in task. Separate from `set_settings` so a failure can be shown to the user.
#[tauri::command(async)]
fn apply_autostart(enable: bool, minimized: bool) -> Result<(), String> {
    autostart::set(enable, minimized)
}

/// Register (or clear, with an empty string) the global shortcut that shows the window.
#[tauri::command]
fn apply_hotkey(app: AppHandle, hotkey: String) -> Result<(), String> {
    if !settings::HOTKEYS.contains(&hotkey.as_str()) {
        return Err("Unknown shortcut".into());
    }
    let r = register_hotkey(&app, &hotkey);
    if r.is_err() {
        // registering clears the old shortcut first; put the saved one back
        let saved = app
            .state::<AppState>()
            .settings
            .lock()
            .unwrap()
            .general
            .hotkey
            .clone();
        let _ = register_hotkey(&app, &saved);
    }
    r
}

fn register_hotkey(app: &AppHandle, spec: &str) -> Result<(), String> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    if spec.is_empty() {
        return Ok(());
    }
    let sc: Shortcut = spec
        .replace("Win", "Super")
        .parse()
        .map_err(|e| format!("{e}"))?;
    gs.on_shortcut(sc, |app, _s, ev| {
        if ev.state() == ShortcutState::Pressed {
            quick::hotkey(app);
        }
    })
    .map_err(|_| "Another program already uses this shortcut".to_string())
}

fn close_to_tray(app: &AppHandle) -> bool {
    app.try_state::<AppState>()
        .is_some_and(|s| s.settings.lock().unwrap().general.close_to_tray)
}

#[tauri::command]
fn get_volumes(state: State<'_, AppState>) -> Vec<VolumeInfo> {
    state.engine.volumes()
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> settings::Settings {
    state.settings.lock().unwrap().clone()
}

/// Validate, save and broadcast. The UI always receives the cleaned value back.
#[tauri::command]
fn set_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: settings::Settings,
) -> Result<settings::Settings, String> {
    let clean = settings.sanitize();
    settings::save(&clean)?;
    *state.settings.lock().unwrap() = clean.clone();
    if !clean.general.remember_searches {
        state.library.clear_recent();
    }
    state.engine.set_drive_config(drive_config(&clean));
    if clean.setup_done {
        state.engine.set_rules(clean.scope_rules()); // rescans only when the folder rules really changed
    }
    let _ = app.emit("settings-changed", &clean);
    Ok(clean)
}

#[tauri::command]
fn settings_info() -> settings::SettingsInfo {
    settings::info()
}

#[tauri::command]
fn open_settings_folder() -> Result<(), String> {
    let (dir, _) = settings::dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Command::new("explorer.exe")
        .arg(&dir)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn reindex(state: State<'_, AppState>) {
    state.engine.rescan();
}

/// Why a path is or is not found: indexed, left out by a rule, missing, still being scanned.
#[tauri::command(async)]
fn explain_path(state: State<'_, AppState>, path: String) -> buster_engine::Explain {
    state.engine.explain(&path)
}

/// The latest indexing events, oldest first.
#[tauri::command]
fn activity_log(state: State<'_, AppState>) -> Vec<buster_engine::LogEntry> {
    state.engine.activity()
}

/// The folders that hold the most indexed files, as (path, count).
#[tauri::command(async)]
fn folder_weights(state: State<'_, AppState>) -> Vec<(String, usize)> {
    state.engine.folder_weights(40)
}

#[tauri::command]
fn get_paused(state: State<'_, AppState>) -> bool {
    state.engine.paused()
}

/// Pause or resume live updates; every window hears about it.
#[tauri::command]
fn set_paused(app: AppHandle, state: State<'_, AppState>, paused: bool) {
    state.engine.set_paused(paused);
    let _ = app.emit("paused", paused);
}

/// Open one of Buster's own help pages in the default browser. Takes an id, never a URL.
#[tauri::command]
fn open_link(id: String) -> Result<(), String> {
    let url = menu::link_for(&format!("help_{id}")).ok_or("unknown link")?;
    shell_open(url)
}

fn shell_open(target: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let (verb, file) = (wide("open"), wide(target));
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if (r as isize) <= 32 {
        return Err("could not open the link".into());
    }
    Ok(())
}

// ------------------------------------------------------------------ duplicates

struct DupFileData {
    path: String,
    size: u64,
    modified: i64,
    removed: bool,
}

struct DupGroupData {
    name: String,
    wasted: u64,
    files: Vec<DupFileData>,
}

struct DupSession {
    seq: u64,
    groups: Vec<DupGroupData>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DupFileDto {
    path: String,
    size: u64,
    modified: i64,
    newest: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DupGroupDto {
    name: String,
    wasted: u64,
    files: Vec<DupFileDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DupReply {
    seq: u64,
    groups: Vec<DupGroupDto>,
    total_groups: usize,
    total_files: usize,
    total_wasted: u64,
    elapsed_ms: f64,
}

/// Folders where duplicates are expected or not the user's own files.
const SKIP_NAMES: [&str; 7] = [
    "node_modules",
    ".git",
    "__pycache__",
    ".cache",
    "$recycle.bin",
    "appdata",
    "system volume information",
];
const SKIP_ROOT: [&str; 5] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "recovery",
];

/// Group files that share a name (and size) using only the index; nothing is read from disk.
#[tauri::command(async)]
fn find_duplicates(
    state: State<'_, AppState>,
    by_size: bool,
    min_size: u64,
    include_all: bool,
) -> Result<DupReply, String> {
    let gen = state.engine.generation().ok_or("Index is not ready yet")?;
    let t = std::time::Instant::now();
    let to_vec = |a: &[&str]| {
        if include_all {
            Vec::new()
        } else {
            a.iter().map(|s| s.to_string()).collect()
        }
    };
    let opts = DupOpts {
        by_size,
        min_size: min_size.max(1),
        skip_names: to_vec(&SKIP_NAMES),
        skip_root_names: to_vec(&SKIP_ROOT),
        max_groups: 2000,
    };
    let res = gen.duplicates(&opts);
    let groups: Vec<DupGroupData> = res
        .groups
        .iter()
        .map(|g| DupGroupData {
            name: g.name.clone(),
            wasted: g.wasted,
            files: g
                .files
                .iter()
                .take(200)
                .map(|f| DupFileData {
                    path: gen.path(f.id),
                    size: f.size,
                    modified: filetime_to_unix_ms(f.mtime),
                    removed: false,
                })
                .collect(),
        })
        .collect();
    let dto = groups
        .iter()
        .map(|g| DupGroupDto {
            name: g.name.clone(),
            wasted: g.wasted,
            files: g
                .files
                .iter()
                .enumerate()
                .map(|(i, f)| DupFileDto {
                    path: f.path.clone(),
                    size: f.size,
                    modified: f.modified,
                    newest: i == 0,
                })
                .collect(),
        })
        .collect();
    let seq = state.seq.fetch_add(1, Ordering::SeqCst) + 1;
    *state.dups.lock().unwrap() = Some(DupSession { seq, groups });
    Ok(DupReply {
        seq,
        groups: dto,
        total_groups: res.total_groups,
        total_files: res.total_files,
        total_wasted: res.total_wasted,
        elapsed_ms: t.elapsed().as_secs_f64() * 1e3,
    })
}

fn dup_path(state: &AppState, seq: u64, group: usize, file: usize) -> Result<String, String> {
    let g = state.dups.lock().unwrap();
    let s = g.as_ref().filter(|s| s.seq == seq).ok_or("stale")?;
    let f = s
        .groups
        .get(group)
        .and_then(|g| g.files.get(file))
        .ok_or("file not found")?;
    if f.removed {
        return Err("already moved to the Recycle Bin".into());
    }
    std::fs::symlink_metadata(&f.path).map_err(|_| "That file no longer exists".to_string())?;
    Ok(f.path.clone())
}

#[tauri::command]
fn dup_reveal(
    state: State<'_, AppState>,
    seq: u64,
    group: usize,
    file: usize,
) -> Result<(), String> {
    let path = dup_path(&state, seq, group, file)?;
    Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{path}\""))
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn dup_open(state: State<'_, AppState>, seq: u64, group: usize, file: usize) -> Result<(), String> {
    let path = dup_path(&state, seq, group, file)?;
    Command::new("explorer.exe")
        .arg(&path)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Serialize)]
struct VerifyReply {
    /// SHA-256 per file of the group (None for files that were removed or could not be read).
    hashes: Vec<Option<String>>,
    identical: bool,
}

fn sha256_file(path: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Read every copy in one group and compare SHA-256 hashes: the only way to be sure copies are identical.
#[tauri::command(async)]
fn verify_duplicates(
    state: State<'_, AppState>,
    seq: u64,
    group: usize,
) -> Result<VerifyReply, String> {
    let paths: Vec<Option<String>> = {
        let g = state.dups.lock().unwrap();
        let s = g.as_ref().filter(|s| s.seq == seq).ok_or("stale")?;
        let grp = s.groups.get(group).ok_or("group not found")?;
        grp.files
            .iter()
            .map(|f| (!f.removed).then(|| f.path.clone()))
            .collect()
    };
    let hashes: Vec<Option<String>> = std::thread::scope(|sc| {
        let hs: Vec<_> = paths
            .iter()
            .map(|p| sc.spawn(move || p.as_deref().and_then(sha256_file)))
            .collect();
        hs.into_iter().map(|h| h.join().ok().flatten()).collect()
    });
    let live: Vec<&Option<String>> = hashes.iter().filter(|h| h.is_some()).collect();
    let identical = live.len() >= 2 && live.iter().all(|h| **h == *live[0]);
    Ok(VerifyReply { hashes, identical })
}

#[derive(serde::Deserialize)]
struct TrashItem {
    group: usize,
    file: usize,
}

#[derive(Serialize)]
struct TrashFailure {
    group: usize,
    file: usize,
    error: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrashReply {
    trashed: usize,
    freed: u64,
    failed: Vec<TrashFailure>,
}

/// Move one file to the Recycle Bin. `FOF_WANTNUKEWARNING` makes Windows ask before permanently deleting when a
/// drive has no Recycle Bin, so this can never silently destroy a file.
fn recycle(path: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, SHFILEOPSTRUCTW};
    if path.len() > 259 || path.contains(['*', '?', '\0']) {
        return Err("path is too long or contains wildcard characters".into());
    }
    let mut from: Vec<u16> = path.encode_utf16().collect();
    from.extend([0, 0]); // the API wants a double-NUL terminated list
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = 3; // FO_DELETE
    op.pFrom = from.as_ptr();
    op.fFlags = (0x0040 | 0x0004 | 0x0400 | 0x4000) as _; // ALLOWUNDO | SILENT | NOERRORUI | WANTNUKEWARNING
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(format!(
            "Windows could not move the file to the Recycle Bin (code {rc})"
        ));
    }
    if op.fAnyOperationsAborted != 0 || std::path::Path::new(path).exists() {
        return Err("cancelled or not removed".into());
    }
    Ok(())
}

/// Move chosen duplicate copies to the Recycle Bin. Paths come from the backend session, at least one copy per
/// group always stays, and a file whose size changed since the scan is refused.
#[tauri::command(async)]
fn trash_duplicates(
    state: State<'_, AppState>,
    seq: u64,
    items: Vec<TrashItem>,
) -> Result<TrashReply, String> {
    let mut guard = state.dups.lock().unwrap();
    let s = guard.as_mut().filter(|s| s.seq == seq).ok_or("stale")?;
    let mut per_group: std::collections::HashMap<usize, std::collections::HashSet<usize>> =
        std::collections::HashMap::new();
    for it in &items {
        let f = s
            .groups
            .get(it.group)
            .and_then(|g| g.files.get(it.file))
            .ok_or("file not found")?;
        if !f.removed {
            per_group.entry(it.group).or_default().insert(it.file);
        }
    }
    for (gi, chosen) in &per_group {
        let keep = s.groups[*gi]
            .files
            .iter()
            .enumerate()
            .filter(|(i, f)| !f.removed && !chosen.contains(i))
            .count();
        if keep == 0 {
            return Err("Refusing to remove every copy of a file. Keep at least one.".into());
        }
    }
    let (mut trashed, mut freed, mut failed) = (0usize, 0u64, Vec::new());
    for (gi, chosen) in per_group {
        let mut chosen: Vec<usize> = chosen.into_iter().collect();
        chosen.sort_unstable();
        for fi in chosen {
            let f = &mut s.groups[gi].files[fi];
            let res = match std::fs::metadata(&f.path) {
                Err(_) => Err("That file no longer exists".to_string()),
                Ok(m) if m.len() != f.size => {
                    Err("The file changed since the scan; scan again".to_string())
                }
                Ok(_) => recycle(&f.path),
            };
            match res {
                Ok(()) => {
                    f.removed = true;
                    trashed += 1;
                    freed += f.size;
                }
                Err(error) => failed.push(TrashFailure {
                    group: gi,
                    file: fi,
                    error,
                }),
            }
        }
    }
    Ok(TrashReply {
        trashed,
        freed,
        failed,
    })
}

#[tauri::command]
fn relaunch_elevated(app: AppHandle) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let (verb, file) = (wide("runas"), wide(&exe.to_string_lossy()));
    // the new copy waits for this one to exit (see `wait_for_parent`)
    let params = wide(&format!("{AFTER_EXIT} {}", std::process::id()));
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            1,
        )
    };
    if (r as isize) <= 32 {
        return Err("Administrator permission was declined".into());
    }
    app.exit(0);
    Ok(())
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        // Windows may refuse to move focus to a program that is not in front; this still lifts the window above the others
        let _ = w.set_always_on_top(true);
        let _ = w.set_always_on_top(false);
    }
}

fn respond_404(r: tauri::UriSchemeResponder) {
    r.respond(
        tauri::http::Response::builder()
            .status(404)
            .body(Vec::new())
            .unwrap(),
    );
}

/// `bthumb://<seq>/<row>/<size>`: thumbnail for a row of the current search. The path is looked up in the
/// backend session, never taken from the URL.
fn thumb_protocol(
    app: &AppHandle,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let parts: Vec<&str> = request.uri().path().trim_matches('/').split('/').collect();
    let parsed = (|| {
        Some((
            parts.first()?.parse::<u64>().ok()?,
            parts.get(1)?.parse::<usize>().ok()?,
            parts.get(2)?.parse::<u32>().ok()?,
        ))
    })();
    let (Some((seq, pos, size)), Some(state)) = (parsed, app.try_state::<AppState>()) else {
        return respond_404(responder);
    };
    let item = match state.session.lock().unwrap().as_mut() {
        Some((s, sess)) if *s == seq => sess.item_at(pos),
        _ => None,
    };
    let Some((path, is_dir)) = item else {
        return respond_404(responder);
    };
    state.pool.submit(thumb::Job {
        path,
        size: size.clamp(16, 512),
        icon_only: is_dir,
        seq,
        respond: Box::new(move |png| match png {
            Some(b) => responder.respond(
                tauri::http::Response::builder()
                    .header("Content-Type", "image/png")
                    .header("Cache-Control", "private, max-age=600")
                    .body((*b).clone())
                    .unwrap(),
            ),
            None => respond_404(responder),
        }),
    });
}

const AFTER_EXIT: &str = "--after-exit";

/// A copy started by "Restart as administrator" waits for the copy that asked for it to exit, so the single-instance
/// check does not take that one for a second running copy and quit.
fn wait_for_parent() {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    let args: Vec<String> = std::env::args().collect();
    let Some(pid) = args
        .iter()
        .position(|a| a == AFTER_EXIT)
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u32>().ok())
    else {
        return;
    };
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 10_000);
            CloseHandle(h);
        }
    }
}

fn main() {
    // the background service and its installer run this same program without opening a window
    let args: Vec<String> = std::env::args().collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    if has(service::RUN) {
        buster_ntfs::service::run_as_service();
        return;
    }
    if has(service::INSTALL) {
        std::process::exit(service::install());
    }
    if has(service::REMOVE) {
        std::process::exit(service::remove());
    }
    wait_for_parent();
    tauri::Builder::default()
        // starting Buster again (shortcut, Start menu) brings the running one to the front instead of opening a second index
        .plugin(tauri_plugin_single_instance::init(
            |app, args, _cwd| match quick::request(&args) {
                Some(q) => quick::show(app, q),
                None => show_main(app),
            },
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("bthumb", |ctx, request, responder| {
            thumb_protocol(ctx.app_handle(), request, responder)
        })
        .setup(|app| {
            let handle = app.handle().clone();
            // Journal batches can arrive many times a second: flag them and let one ticker emit at most every 1.5 s.
            let dirty = Arc::new(AtomicBool::new(false));
            let (dirty_w, handle_t) = (dirty.clone(), app.handle().clone());
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                if dirty_w.swap(false, Ordering::Relaxed) {
                    let _ = handle_t.emit("index-changed", ());
                }
            });
            let initial = settings::load();
            let vol_handle = app.handle().clone();
            let engine = Engine::start(
                EngineOptions {
                    drives: drive_config(&initial),
                    rules: initial.scope_rules(),
                    cache_path: Some(settings::cache_path()),
                    app_version: env!("CARGO_PKG_VERSION").into(),
                    wait_for_setup: !initial.setup_done,
                },
                move |s| {
                    let _ = handle.emit("engine-status", s);
                },
                move || dirty.store(true, Ordering::Relaxed),
                move |v| {
                    let _ = vol_handle.emit("volumes-changed", v);
                },
            );
            let seq = Arc::new(AtomicU64::new(0));
            app.manage(AppState {
                engine,
                pool: thumb::Pool::new(seq.clone()),
                seq,
                session: Mutex::new(None),
                settings: Mutex::new(initial),
                dups: Mutex::new(None),
                quick: quick::Quick::default(),
                library: library::Library::load(),
            });
            app.set_menu(menu::build(app.handle())?)?;
            {
                let st = app.state::<AppState>();
                let hotkey = st.settings.lock().unwrap().general.hotkey.clone();
                if !hotkey.is_empty() {
                    let _ = register_hotkey(app.handle(), &hotkey);
                }
            }

            apply_zoom(
                app.handle(),
                app.state::<AppState>().settings.lock().unwrap().ui_scale,
            );
            if let Some(w) = app.get_webview_window("main") {
                let _ = window_vibrancy::apply_mica(&w, None); // Windows 11 only; silently plain on older builds
                                                               // the window is created hidden so a start at sign-in never flashes it
                if !std::env::args().any(|a| a == "--background") {
                    let _ = w.show();
                }
            }

            let show = MenuItem::with_id(app, "show", "Show Buster", true, None::<&str>)?;
            let quick = MenuItem::with_id(app, "quick", "Quick search", true, None::<&str>)?;
            let pause = MenuItem::with_id(
                app,
                "pause",
                "Pause / resume live updates",
                true,
                None::<&str>,
            )?;
            let quit = MenuItem::with_id(app, "quit", "Quit Buster", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quick, &pause, &quit])?;
            TrayIconBuilder::new()
                .icon(
                    app.default_window_icon()
                        .cloned()
                        .ok_or("missing window icon")?,
                )
                .tooltip("Buster")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "show" => show_main(app),
                    "quick" => quick::show(app, None),
                    "pause" => {
                        if let Some(s) = app.try_state::<AppState>() {
                            let now = !s.engine.paused();
                            s.engine.set_paused(now);
                            let _ = app.emit("paused", now);
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = e
                    {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;
            if let Some(q) = quick::request(&std::env::args().collect::<Vec<_>>()) {
                quick::show(app.handle(), q);
            }
            Ok(())
        })
        .on_menu_event(|app, e| {
            let id = e.id().as_ref();
            if let Some(url) = menu::link_for(id) {
                let _ = shell_open(url);
            } else if id == "reindex" {
                if let Some(s) = app.try_state::<AppState>() {
                    s.engine.rescan();
                }
            } else if id == "quick" {
                quick::show(app, None);
            } else if id == "settings_folder" {
                let _ = open_settings_folder();
            } else {
                let _ = app.emit("menu", id); // the UI owns view state
            }
        })
        .on_window_event(|w, e| match e {
            tauri::WindowEvent::CloseRequested { api, .. } if w.label() == "main" => {
                if close_to_tray(w.app_handle()) {
                    api.prevent_close(); // keep running in the tray; "Quit" in the tray menu really exits
                    let _ = w.hide();
                }
            }
            tauri::WindowEvent::Focused(false) if w.label() == quick::LABEL => {
                quick::lost_focus(w.app_handle());
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            get_status,
            search,
            search_page,
            probe,
            copy_selection,
            export_results,
            facets,
            reveal,
            open_item,
            shell_menu,
            preview_text,
            drag_out,
            actions::run_action,
            changes::rename_item,
            changes::trash_items,
            stop_content,
            library::pin_selection,
            library::library_list,
            library::library_open,
            library::library_unpin,
            library::library_clear_recent,
            relaunch_elevated,
            service::service_info,
            service::service_setup,
            extension_stats,
            get_settings,
            set_settings,
            settings_info,
            open_settings_folder,
            reindex,
            explain_path,
            activity_log,
            folder_weights,
            get_paused,
            set_paused,
            open_link,
            get_volumes,
            find_duplicates,
            verify_duplicates,
            trash_duplicates,
            dup_reveal,
            dup_open,
            quick::quick_search,
            quick::quick_act,
            quick::quick_take,
            quick::quick_hide,
            quick::quick_resize,
            quick::quick_to_main,
            list_drives,
            known_folders,
            pick_folder,
            finish_setup,
            apply_autostart,
            apply_hotkey
        ])
        .build(tauri::generate_context!())
        .expect("error while building Buster")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(s) = app.try_state::<AppState>() {
                    s.engine.shutdown(); // stops the watchers and saves the index so the next start is instant
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_text_helpers() {
        assert_eq!(utc_text(0), "");
        assert_eq!(utc_text(31_536_000_000), "1971-01-01 00:00:00");
        assert_eq!(utc_text(1_700_000_000_000), "2023-11-14 22:13:20");
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    }
}
