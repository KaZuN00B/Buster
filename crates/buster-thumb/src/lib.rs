//! Thumbnails from the Windows shell: the same thumbnail providers Explorer uses (images, video, PDF and Office
//! when their handlers are installed). Falls back to the file-type icon. Output is a PNG.

use std::ffi::c_void;
use windows::core::HSTRING;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::System::Com::{CoInitializeEx, IBindCtx, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK,
    SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY,
};

/// Call once on every thread that renders thumbnails.
pub fn init_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

#[derive(Debug, PartialEq)]
pub enum Kind {
    /// A real content thumbnail.
    Thumbnail,
    /// Only the file-type icon was available.
    Icon,
}

/// Render `path` at up to `size` x `size` pixels as PNG. Tries a content thumbnail first, then the icon.
/// `icon_only` skips content thumbnails (folders: Explorer-style folder previews cost ~1 s each).
pub fn render(path: &str, size: u32, icon_only: bool) -> Result<(Vec<u8>, Kind), String> {
    if icon_only {
        return get_image(path, size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .map(|p| (p, Kind::Icon));
    }
    match get_image(path, size, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK) {
        Ok(png) => Ok((png, Kind::Thumbnail)),
        Err(_) => {
            get_image(path, size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).map(|p| (p, Kind::Icon))
        }
    }
}

fn get_image(path: &str, size: u32, flags: SIIGBF) -> Result<Vec<u8>, String> {
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path), None::<&IBindCtx>)
                .map_err(|e| e.to_string())?;
        let hbm = item
            .GetImage(
                SIZE {
                    cx: size as i32,
                    cy: size as i32,
                },
                flags,
            )
            .map_err(|e| e.to_string())?;
        let out = bitmap_to_png(hbm);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        out
    }
}

unsafe fn bitmap_to_png(hbm: windows::Win32::Graphics::Gdi::HBITMAP) -> Result<Vec<u8>, String> {
    let mut bm = BITMAP::default();
    if GetObjectW(
        HGDIOBJ(hbm.0),
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut _ as *mut c_void),
    ) == 0
    {
        return Err("GetObject failed".into());
    }
    let (w, h) = (bm.bmWidth as usize, bm.bmHeight as usize);
    if w == 0 || h == 0 {
        return Err("empty bitmap".into());
    }
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w as i32,
        biHeight: -(h as i32), // top-down
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let mut px = vec![0u8; w * h * 4];
    let dc = GetDC(None);
    let lines = GetDIBits(
        dc,
        hbm,
        0,
        h as u32,
        Some(px.as_mut_ptr() as *mut c_void),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, dc);
    if lines == 0 {
        return Err("GetDIBits failed".into());
    }
    // BGRA (premultiplied) -> RGBA (straight). Bitmaps without alpha report alpha 0 everywhere: make them opaque.
    let has_alpha = px.chunks_exact(4).any(|p| p[3] != 0);
    for p in px.chunks_exact_mut(4) {
        let (b, g, r, a) = (p[0], p[1], p[2], if has_alpha { p[3] } else { 255 });
        let un = |c: u8| {
            if a == 0 || a == 255 {
                c
            } else {
                ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8
            }
        };
        p.copy_from_slice(&[un(r), un(g), un(b), a]);
    }
    let mut out = Vec::with_capacity(w * h / 2);
    let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header()
        .map_err(|e| e.to_string())?
        .write_image_data(&px)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Show the Windows "choose a folder" dialog and return the chosen path, or None if the user cancelled.
/// Runs on its own thread (the dialog needs a single-threaded COM apartment). `owner` is a window handle or 0.
pub fn pick_folder(owner: isize, title: &str) -> Option<String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };
    let title = title.to_string();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = (|| -> Option<String> {
            let dlg: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let opts = dlg.GetOptions().ok()?;
            dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
                .ok()?;
            dlg.SetTitle(&HSTRING::from(title.as_str())).ok()?;
            let owner = if owner == 0 {
                None
            } else {
                Some(HWND(owner as *mut c_void))
            };
            dlg.Show(owner).ok()?; // an error here means the user cancelled
            let item = dlg.GetResult().ok()?;
            let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = name.to_string().ok();
            CoTaskMemFree(Some(name.0 as *const c_void));
            s
        })();
        CoUninitialize();
        result
    })
    .join()
    .ok()
    .flatten()
}

/// The user's standard folders (Documents, Desktop, ...) that exist, as (name, path), for the setup screen.
pub fn known_folders() -> Vec<(String, String)> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
        FOLDERID_Pictures, FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
    };
    let wanted = [
        ("Documents", FOLDERID_Documents),
        ("Desktop", FOLDERID_Desktop),
        ("Downloads", FOLDERID_Downloads),
        ("Pictures", FOLDERID_Pictures),
        ("Music", FOLDERID_Music),
        ("Videos", FOLDERID_Videos),
    ];
    wanted
        .iter()
        .filter_map(|(name, id)| unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let path = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const c_void));
            path.filter(|s| std::path::Path::new(s).is_dir())
                .map(|s| (name.to_string(), s))
        })
        .collect()
}
