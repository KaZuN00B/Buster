//! Start Buster at sign-in. The index needs administrator rights, so a plain "Run" registry entry would raise a
//! UAC prompt at every sign-in. A scheduled task that runs with the highest available privileges starts it silently
//! instead, and is created (and removed) only when the user switches the option on (and off) in Settings.

use std::os::windows::process::CommandExt;
use std::process::Command;

const TASK: &str = "Buster";
const NO_WINDOW: u32 = 0x0800_0000;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn schtasks(args: &[&str]) -> Result<(), String> {
    let out = Command::new("schtasks.exe")
        .args(args)
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if msg.is_empty() {
            "schtasks failed".into()
        } else {
            msg
        })
    }
}

/// Create or remove the sign-in task. `minimized` adds `--background`, which keeps the window hidden in the tray.
pub fn set(enable: bool, minimized: bool) -> Result<(), String> {
    if !enable {
        // Removing a task that does not exist is not an error for the user.
        let _ = schtasks(&["/Delete", "/TN", TASK, "/F"]);
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let user = format!(
        "{}\\{}",
        std::env::var("USERDOMAIN").unwrap_or_default(),
        std::env::var("USERNAME").unwrap_or_default()
    );
    let file = std::env::temp_dir().join(format!("buster_task_{}.xml", std::process::id()));
    std::fs::write(&file, task_file(&exe.to_string_lossy(), &user, minimized))
        .map_err(|e| e.to_string())?;
    let r = schtasks(&[
        "/Create",
        "/TN",
        TASK,
        "/XML",
        &file.to_string_lossy(),
        "/F",
    ]);
    let _ = std::fs::remove_file(&file);
    r.map_err(|e| {
        format!("Could not create the sign-in task (administrator rights are needed): {e}")
    })
}

/// The task definition as a file `schtasks /XML` accepts: UTF-16 with a byte order mark (it rejects UTF-8).
fn task_file(exe: &str, user: &str, minimized: bool) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Buster file search at sign-in.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>{args}</Arguments></Exec></Actions>
</Task>"#,
        user = xml_escape(user),
        exe = xml_escape(exe),
        args = if minimized { "--background" } else { "" },
    );
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(b: &[u8]) -> String {
        assert_eq!(
            &b[..2],
            &[0xFF, 0xFE],
            "schtasks needs a UTF-16 byte order mark"
        );
        let units: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn task_file_is_utf16_and_escaped() {
        let x = decode(&task_file("C:\\Tools & Co\\Buster.exe", "PC\\me", true));
        assert!(x.starts_with(r#"<?xml version="1.0" encoding="UTF-16"?>"#));
        assert!(x.contains("<Command>C:\\Tools &amp; Co\\Buster.exe</Command>"));
        assert!(x.contains("<Arguments>--background</Arguments>"));
        assert!(x.contains("HighestAvailable") && x.contains("<UserId>PC\\me</UserId>"));
        assert!(decode(&task_file("C:\\a.exe", "u", false)).contains("<Arguments></Arguments>"));
    }
}
