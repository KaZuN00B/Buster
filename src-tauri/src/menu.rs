//! Native Windows menu bar. Items either act in the backend (re-index, open folder, links, exit) or are forwarded
//! to the UI as a `menu` event carrying the item id, because the UI owns view state.

use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{AppHandle, Wry};

pub const DOCS: &str = "https://github.com/KaZuN00B/Buster#readme";
pub const ISSUES: &str = "https://github.com/KaZuN00B/Buster/issues/new/choose";
pub const RELEASES: &str = "https://github.com/KaZuN00B/Buster/releases";

pub fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, text: &str| MenuItemBuilder::with_id(id, text).build(app);
    let accel = |id: &str, text: &str, a: &str| {
        MenuItemBuilder::with_id(id, text).accelerator(a).build(app)
    };

    let file = SubmenuBuilder::new(app, "&File")
        .item(&item("open", "&Open\tEnter")?)
        .item(&item("reveal", "Show in &Explorer\tCtrl+Enter")?)
        .item(&accel("copy_path", "Copy &path", "CmdOrCtrl+Shift+C")?)
        .separator()
        .item(&accel("reindex", "&Re-index now", "CmdOrCtrl+Shift+R")?)
        .item(&item("settings_folder", "Open settings &folder")?)
        .separator()
        .item(&PredefinedMenuItem::quit(app, Some("E&xit"))?)
        .build()?;

    let edit = SubmenuBuilder::new(app, "&Edit")
        .item(&accel("focus_search", "&Find", "CmdOrCtrl+F")?)
        .item(&item("clear_search", "&Clear search\tEsc")?)
        .separator()
        .item(&PredefinedMenuItem::cut(app, None)?)
        .item(&PredefinedMenuItem::copy(app, None)?)
        .item(&PredefinedMenuItem::paste(app, None)?)
        .item(&PredefinedMenuItem::select_all(app, None)?)
        .build()?;

    let theme = SubmenuBuilder::new(app, "&Theme")
        .item(&item("theme_system", "&System")?)
        .item(&item("theme_light", "&Light")?)
        .item(&item("theme_dark", "&Dark")?)
        .build()?;

    let view = SubmenuBuilder::new(app, "&View")
        .item(&item("view_details", "&Details list")?)
        .item(&item("view_thumbs", "T&humbnails")?)
        .item(&accel("toggle_preview", "&Preview pane", "CmdOrCtrl+P")?)
        .separator()
        .item(&item("zoom_in", "Larger thumbnails\tCtrl++")?)
        .item(&item("zoom_out", "Smaller thumbnails\tCtrl+-")?)
        .item(&item("zoom_reset", "Reset thumbnail size\tCtrl+0")?)
        .separator()
        .item(&theme)
        .item(&PredefinedMenuItem::fullscreen(app, Some("&Full screen"))?)
        .build()?;

    let tools = SubmenuBuilder::new(app, "&Tools")
        .item(&accel("duplicates", "Find &duplicates", "CmdOrCtrl+D")?)
        .item(&item("largest", "&Largest files")?)
        .item(&item("library", "&Pinned and recent files")?)
        .item(&item("check_path", "Why isn't a file &found…")?)
        .item(&item("activity", "&Activity log")?)
        .item(&item("pause", "&Pause / resume live updates")?)
        .separator()
        .item(&accel("file_types", "File &types", "CmdOrCtrl+T")?)
        .item(&accel("settings", "&Settings", "CmdOrCtrl+,")?)
        .item(&item("setup", "Setup &wizard…")?)
        .build()?;

    let help = SubmenuBuilder::new(app, "&Help")
        .item(&item("help_docs", "&Documentation")?)
        .item(&item("help_issue", "&Report an issue")?)
        .item(&item("help_releases", "Check for &updates")?)
        .separator()
        .item(&item("shortcuts", "&Keyboard shortcuts")?)
        .item(&item("about", "&About Buster")?)
        .build()?;

    MenuBuilder::new(app)
        .items(&[&file, &edit, &view, &tools, &help])
        .build()
}

/// Help items that open a web page; everything else is handled by the backend or forwarded to the UI.
pub fn link_for(id: &str) -> Option<&'static str> {
    match id {
        "help_docs" => Some(DOCS),
        "help_issue" => Some(ISSUES),
        "help_releases" => Some(RELEASES),
        _ => None,
    }
}
