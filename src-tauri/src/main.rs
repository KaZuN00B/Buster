#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod menu;
mod settings;
mod thumb;

use buster_engine::{Engine, Row, Session, SortKey, Status};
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
    kinds: u16,
    exts: Vec<String>,
    sort: SortKey,
    desc: bool,
    limit: u32,
) -> Result<SearchReply, String> {
    validate_query(&query)?;
    if exts.len() > 200 || exts.iter().any(|e| e.len() > 16) {
        return Err("too many or too long extensions".into());
    }
    let gen = state.engine.generation().ok_or("Index is not ready yet")?;
    let seq = state.seq.fetch_add(1, Ordering::SeqCst) + 1;
    let t = std::time::Instant::now();
    let limit = (limit as usize).clamp(1, MAX_PAGE);
    let mut s = Session::new(gen, &query, kinds, &exts, sort, desc, limit);
    let rows = s.rows(0, limit);
    let (known, complete) = s.known();
    let elapsed_ms = t.elapsed().as_secs_f64() * 1e3;
    if !complete {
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
    })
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

#[tauri::command]
fn relaunch_elevated(app: AppHandle) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let (verb, file) = (wide("runas"), wide(&exe.to_string_lossy()));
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

fn main() {
    tauri::Builder::default()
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
            let engine = Engine::start(
                move |s| {
                    let _ = handle.emit("engine-status", s);
                },
                move || dirty.store(true, Ordering::Relaxed),
            );
            let seq = Arc::new(AtomicU64::new(0));
            app.manage(AppState {
                engine,
                pool: thumb::Pool::new(seq.clone()),
                seq,
                session: Mutex::new(None),
                settings: Mutex::new(settings::load()),
            });
            app.set_menu(menu::build(app.handle())?)?;

            if let Some(w) = app.get_webview_window("main") {
                let _ = window_vibrancy::apply_mica(&w, None); // Windows 11 only; silently plain on older builds
            }

            let show = MenuItem::with_id(app, "show", "Show Buster", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Buster", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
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
            } else if id == "settings_folder" {
                let _ = open_settings_folder();
            } else {
                let _ = app.emit("menu", id); // the UI owns view state
            }
        })
        .on_window_event(|w, e| {
            if let tauri::WindowEvent::Destroyed = e {
                if let Some(s) = w.app_handle().try_state::<AppState>() {
                    s.engine.stop();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            get_status,
            search,
            search_page,
            reveal,
            open_item,
            relaunch_elevated,
            extension_stats,
            get_settings,
            set_settings,
            settings_info,
            open_settings_folder,
            reindex,
            open_link
        ])
        .run(tauri::generate_context!())
        .expect("error while running Buster");
}
