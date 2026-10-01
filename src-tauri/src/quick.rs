//! The quick search bar: a small frameless window that the global shortcut (or `--quick`) shows above everything.
//! It keeps its own search session, so the results in the main window are never disturbed.

use crate::{show_main, validate_query, AppState};
use buster_engine::{Filters, Row, Session, SortKey};
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

pub const LABEL: &str = "quick";
const WIDTH: f64 = 720.0;
const ROWS: usize = 8;
/// Losing focus this soon after showing is the window still being activated, not the user clicking away.
const GRACE_MS: u128 = 500;
/// A bar nobody has opened for this long is closed to give back its memory (about 100 MB); opening it again takes a moment.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// `BUSTER_QUICK_IDLE_SECS` shortens the idle time, for testing the clean-up.
fn idle_time() -> Duration {
    std::env::var("BUSTER_QUICK_IDLE_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(IDLE, Duration::from_secs)
}

#[derive(Default)]
pub struct Quick {
    session: Mutex<Option<(u64, Session)>>,
    seq: AtomicU64,
    shown: Mutex<Option<Instant>>,
    /// When the bar was last hidden; None while it is showing.
    hidden_since: Mutex<Option<Instant>>,
    /// Text for the next appearance (from `--query`, or from the main window).
    pending: Mutex<Option<String>>,
}

/// `--quick` and `--query <text>` on the command line (also from a second start, which hands them to this copy).
/// Some(None) = show the bar, Some(Some(text)) = show it with that text.
pub fn request(args: &[String]) -> Option<Option<String>> {
    let at = args.iter().position(|a| a == "--query");
    let text = at
        .and_then(|i| args.get(i + 1))
        .filter(|q| validate_query(q).is_ok())
        .cloned();
    (at.is_some() || args.iter().any(|a| a == "--quick")).then_some(text)
}

/// The global shortcut: opens what the setting says, and closes the bar when it is already open.
pub fn hotkey(app: &AppHandle) {
    let window = app
        .try_state::<AppState>()
        .is_some_and(|s| s.settings.lock().unwrap().general.hotkey_target == "window");
    if window {
        show_main(app);
    } else if app
        .get_webview_window(LABEL)
        .is_some_and(|w| w.is_visible().unwrap_or(false))
    {
        hide(app);
    } else {
        show(app, None);
    }
}

fn build(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let mut b = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("quick.html".into()))
        .title("Buster quick search")
        .inner_size(WIDTH, 120.0)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false);
    // WebView2 refuses two windows with different browser options on one data folder: use the main window's.
    if let Some(args) = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .and_then(|w| w.additional_browser_args.clone())
    {
        b = b.additional_browser_args(&args);
    }
    let w = b.build()?;
    let _ = w.remove_menu(); // the app menu is for the main window
    watch_idle(app.clone());
    Ok(w)
}

/// Close the window after `IDLE` without use. One thread per window, gone with it.
fn watch_idle(app: AppHandle) {
    let idle_after = idle_time();
    std::thread::spawn(move || loop {
        std::thread::sleep((idle_after / 2).clamp(Duration::from_secs(2), Duration::from_secs(30)));
        let Some(w) = app.get_webview_window(LABEL) else {
            return;
        };
        let idle = app.try_state::<AppState>().is_some_and(|s| {
            s.quick
                .hidden_since
                .lock()
                .unwrap()
                .is_some_and(|t| t.elapsed() > idle_after)
        });
        if idle && !w.is_visible().unwrap_or(true) {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(w) = handle.get_webview_window(LABEL) {
                    let _ = w.destroy();
                }
            });
            return;
        }
    });
}

/// Horizontally centered, about a fifth down, on the screen the mouse is on.
fn place(app: &AppHandle, w: &WebviewWindow) {
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let (Some(m), Ok(size)) = (monitor, w.outer_size()) else {
        let _ = w.center();
        return;
    };
    let x = m.position().x + (m.size().width as i32 - size.width as i32) / 2;
    let y = m.position().y + (m.size().height as f64 * 0.18) as i32;
    let _ = w.set_position(PhysicalPosition::new(x, y));
}

pub fn show(app: &AppHandle, query: Option<String>) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let app = handle;
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        if !state.settings.lock().unwrap().setup_done {
            return show_main(&app); // nothing is indexed until the setup is finished
        }
        let w = match app.get_webview_window(LABEL) {
            Some(w) => w,
            None => match build(&app) {
                Ok(w) => w,
                Err(_) => return show_main(&app),
            },
        };
        *state.quick.pending.lock().unwrap() = query;
        place(&app, &w);
        *state.quick.shown.lock().unwrap() = Some(Instant::now());
        *state.quick.hidden_since.lock().unwrap() = None;
        let _ = w.show();
        let _ = w.set_focus();
        let _ = app.emit_to(LABEL, "quick-show", ());
    });
}

fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.hide();
        if let Some(s) = app.try_state::<AppState>() {
            *s.quick.hidden_since.lock().unwrap() = Some(Instant::now());
        }
    }
}

/// Clicking anywhere else closes the bar.
pub fn lost_focus(app: &AppHandle) {
    let recent = app.try_state::<AppState>().is_some_and(|s| {
        s.quick
            .shown
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed().as_millis() < GRACE_MS)
    });
    if !recent {
        hide(app);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickReply {
    seq: u64,
    rows: Vec<Row>,
    known: usize,
    complete: bool,
}

/// Best matches first, a few rows only. Type, size and date filters come from the query tokens the UI parsed.
#[tauri::command(async)]
pub fn quick_search(
    state: State<'_, AppState>,
    query: String,
    filters: Filters,
) -> Result<QuickReply, String> {
    validate_query(&query)?;
    if filters.exts.len() > 200 || filters.exts.iter().any(|e| e.len() > 16) {
        return Err("too many or too long extensions".into());
    }
    let gen = state.engine.generation().ok_or("Index is not ready yet")?;
    let filters = Filters {
        hide_hidden: !state.settings.lock().unwrap().general.show_hidden,
        ..filters
    };
    let seq = state.quick.seq.fetch_add(1, Ordering::SeqCst) + 1;
    let filters = Filters {
        content: Vec::new(), // searching inside files runs in the main window
        ..filters
    };
    let mut s = Session::new(gen, &query, &filters, SortKey::Relevance, false, ROWS);
    let rows = s.rows(0, ROWS);
    let (known, complete) = s.known();
    *state.quick.session.lock().unwrap() = Some((seq, s));
    Ok(QuickReply {
        seq,
        rows,
        known,
        complete,
    })
}

/// Open or show in Explorer a row of the bar's own search; the path comes from the backend session.
#[tauri::command]
pub fn quick_act(
    app: AppHandle,
    state: State<'_, AppState>,
    seq: u64,
    pos: u32,
    action: String,
) -> Result<(), String> {
    let path = match state.quick.session.lock().unwrap().as_mut() {
        Some((s, sess)) if *s == seq => sess.path_at(pos as usize).ok_or("row not found")?,
        _ => return Err("stale".into()),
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
        crate::library::note_opened(&state, &path);
    }
    hide(&app);
    Ok(())
}

/// Text to start with when the bar appears (`--query`, "open in the bar"), once.
#[tauri::command]
pub fn quick_take(app: AppHandle, state: State<'_, AppState>) -> Option<String> {
    if let Some(w) = app.get_webview_window(LABEL) {
        if w.is_visible().unwrap_or(false) {
            let _ = w.set_focus(); // the window was created a moment ago; ask for the keyboard again now that it is ready
        }
    }
    state.quick.pending.lock().unwrap().take()
}

#[tauri::command]
pub fn quick_hide(app: AppHandle) {
    hide(&app);
}

/// The page sizes the window to its card: the window is transparent, so extra height would swallow clicks.
#[tauri::command]
pub fn quick_resize(app: AppHandle, height: f64) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.set_size(LogicalSize::new(WIDTH, height.clamp(60.0, 800.0)));
    }
}

/// Carry on in the main window: it shows and runs the same query.
#[tauri::command]
pub fn quick_to_main(app: AppHandle, query: String) -> Result<(), String> {
    validate_query(&query)?;
    hide(&app);
    show_main(&app);
    let _ = app.emit_to("main", "run-query", query);
    Ok(())
}
