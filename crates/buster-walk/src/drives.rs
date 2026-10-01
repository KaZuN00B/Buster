//! Which drives exist right now, and what kind they are.

use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    /// Mapped network drive.
    Remote,
}

#[derive(Clone, Debug)]
pub struct DriveInfo {
    /// ASCII drive letter, for example `b'E'`.
    pub letter: u8,
    pub kind: DriveKind,
    /// File system name such as `NTFS`, `exFAT`, `FAT32`, `ReFS`; empty for network drives.
    pub fs: String,
    pub label: String,
    /// Volume serial number (0 when unknown, for example network drives).
    pub serial: u32,
}

fn utf16_to_string(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Fixed, removable and mapped network drives that are ready. Empty card readers and optical drives are skipped.
/// Network drives are not queried for a label or file system, because that call can block for a long time when the
/// server is unreachable.
pub fn drives() -> Vec<DriveInfo> {
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u8 {
        if mask >> i & 1 == 0 {
            continue;
        }
        let letter = b'A' + i;
        let root: Vec<u16> = format!("{}:\\", letter as char)
            .encode_utf16()
            .chain([0])
            .collect();
        let kind = match unsafe { GetDriveTypeW(root.as_ptr()) } {
            2 => DriveKind::Removable,
            3 => DriveKind::Fixed,
            4 => {
                out.push(DriveInfo {
                    letter,
                    kind: DriveKind::Remote,
                    fs: String::new(),
                    label: String::new(),
                    serial: 0,
                });
                continue;
            }
            _ => continue,
        };
        let (mut label, mut fs, mut serial) = ([0u16; 261], [0u16; 32], 0u32);
        let ok = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                label.as_mut_ptr(),
                261,
                &mut serial,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs.as_mut_ptr(),
                32,
            )
        };
        if ok != 0 {
            out.push(DriveInfo {
                letter,
                kind,
                fs: utf16_to_string(&fs),
                label: utf16_to_string(&label),
                serial,
            });
        }
    }
    out
}
