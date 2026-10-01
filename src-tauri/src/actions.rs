//! Custom actions: a program and arguments the user defined in Settings, run on the chosen results.
//! The page only names an action id and list positions; paths come from the backend's own search session.

use crate::{items_of, AppState};
use std::path::Path;
use std::process::Command;
use tauri::State;

/// Most files one action is started for at once (one process each).
const MAX_FILES: usize = 10;

/// Split `template` into arguments (spaces separate, double quotes group) and fill in the placeholders per argument,
/// so a path with spaces stays one argument. `{line}` is the line a search inside files found its text on (1 otherwise).
pub fn expand(template: &str, path: &str, line: Option<u32>) -> Vec<String> {
    let p = Path::new(path);
    let name = p
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let dir = p
        .parent()
        .map_or(String::new(), |d| d.to_string_lossy().into_owned());
    let mut args = Vec::new();
    let (mut cur, mut quoted, mut any) = (String::new(), false, false);
    for c in template.chars() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if any {
                    args.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => (cur.push(c), any = true).1,
        }
    }
    if any {
        args.push(cur);
    }
    args.into_iter()
        .map(|a| {
            a.replace("{path}", path)
                .replace("{name}", &name)
                .replace("{dir}", &dir)
                .replace("{line}", &line.unwrap_or(1).to_string())
        })
        .collect()
}

/// Run the action `id` once for each chosen file (up to ten). Does not wait for the program. Returns how many were started.
#[tauri::command(async)]
pub fn run_action(
    state: State<'_, AppState>,
    seq: u64,
    positions: Vec<u32>,
    id: String,
) -> Result<usize, String> {
    let action = state
        .settings
        .lock()
        .unwrap()
        .actions
        .iter()
        .find(|a| a.id == id)
        .cloned()
        .ok_or("That action no longer exists")?;
    let paths: Vec<(String, Option<u32>)> = items_of(&state, seq, &positions)?
        .into_iter()
        .filter(|(p, _)| std::fs::symlink_metadata(p).is_ok())
        .collect();
    if paths.is_empty() {
        return Err("That file no longer exists".into());
    }
    if paths.len() > MAX_FILES {
        return Err(format!(
            "Choose at most {MAX_FILES} items: {} would start {} programs",
            action.name,
            paths.len()
        ));
    }
    for (path, line) in &paths {
        let mut c = Command::new(&action.program);
        c.args(expand(&action.args, path, *line));
        if let Some(dir) = Path::new(path).parent().filter(|d| d.is_dir()) {
            c.current_dir(dir);
        }
        c.spawn()
            .map_err(|e| format!("Could not start {}: {e}", action.program))?;
    }
    Ok(paths.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_fill_in_after_the_split() {
        let p = r"C:\My Docs\a b.txt";
        assert_eq!(expand("{path}", p, None), [p]);
        assert_eq!(
            expand("-g {path}:{line}", p, Some(42)),
            ["-g", &format!("{p}:42")]
        );
        assert_eq!(
            expand("{line}", p, None),
            ["1"],
            "the first line when there is no match line"
        );
        assert_eq!(
            expand(r#"--open "{dir}" -n {name} --flag"#, p, None),
            ["--open", r"C:\My Docs", "-n", "a b.txt", "--flag"]
        );
        assert_eq!(
            expand(r#"/c "" x"#, p, None),
            ["/c", "", "x"],
            "an empty pair of quotes is an argument"
        );
        assert!(expand("   ", p, None).is_empty());
    }
}
