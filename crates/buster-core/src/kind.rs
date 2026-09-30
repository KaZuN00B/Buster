//! File kind classification by extension. One byte per record; drives the type filters in the UI.

pub const OTHER: u8 = 0;
pub const FOLDER: u8 = 1;
pub const IMAGE: u8 = 2;
pub const VIDEO: u8 = 3;
pub const AUDIO: u8 = 4;
pub const PDF: u8 = 5;
pub const WORD: u8 = 6;
pub const EXCEL: u8 = 7;
pub const POWERPOINT: u8 = 8;
pub const TEXT: u8 = 9;
pub const ARCHIVE: u8 = 10;
pub const APP: u8 = 11;

/// Bit for `kind` in a filter mask (0 mask = no filtering).
pub const fn bit(kind: u8) -> u16 {
    1 << kind
}

pub fn kind_of(name: &str, is_dir: bool) -> u8 {
    if is_dir {
        return FOLDER;
    }
    let Some(dot) = name.rfind('.') else {
        return OTHER;
    };
    let ext = &name.as_bytes()[dot + 1..];
    if ext.is_empty() || ext.len() > 6 {
        return OTHER;
    }
    let mut buf = [0u8; 6];
    for (d, s) in buf.iter_mut().zip(ext) {
        *d = s.to_ascii_lowercase();
    }
    match &buf[..ext.len()] {
        b"jpg" | b"jpeg" | b"png" | b"gif" | b"bmp" | b"webp" | b"heic" | b"heif" | b"tif"
        | b"tiff" | b"svg" | b"ico" | b"raw" | b"cr2" | b"nef" | b"arw" | b"dng" | b"avif"
        | b"jfif" => IMAGE,
        b"mp4" | b"mkv" | b"avi" | b"mov" | b"wmv" | b"flv" | b"webm" | b"m4v" | b"mpg"
        | b"mpeg" | b"3gp" | b"vob" => VIDEO,
        b"mp3" | b"wav" | b"flac" | b"aac" | b"ogg" | b"m4a" | b"wma" | b"opus" | b"aiff"
        | b"mid" | b"midi" => AUDIO,
        b"pdf" => PDF,
        b"doc" | b"docx" | b"docm" | b"rtf" | b"odt" | b"dot" | b"dotx" => WORD,
        b"xls" | b"xlsx" | b"xlsm" | b"xlsb" | b"csv" | b"ods" | b"xlt" | b"xltx" => EXCEL,
        b"ppt" | b"pptx" | b"pptm" | b"odp" | b"pps" | b"ppsx" => POWERPOINT,
        b"txt" | b"md" | b"log" | b"json" | b"xml" | b"yml" | b"yaml" | b"toml" | b"ini"
        | b"cfg" | b"rs" | b"js" | b"ts" | b"tsx" | b"jsx" | b"py" | b"c" | b"cpp" | b"h"
        | b"hpp" | b"cs" | b"java" | b"go" | b"html" | b"htm" | b"css" | b"sql" | b"sh"
        | b"bat" | b"cmd" | b"ps1" | b"php" | b"rb" | b"swift" | b"kt" | b"lua" => TEXT,
        b"zip" | b"7z" | b"rar" | b"tar" | b"gz" | b"bz2" | b"xz" | b"cab" | b"iso" => ARCHIVE,
        b"exe" | b"msi" | b"appx" | b"msix" => APP,
        _ => OTHER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_case_insensitively() {
        assert_eq!(kind_of("Photo.JPG", false), IMAGE);
        assert_eq!(kind_of("a.b.Docx", false), WORD);
        assert_eq!(kind_of("report.PDF", false), PDF);
        assert_eq!(kind_of("Budget.xlsx", false), EXCEL);
        assert_eq!(kind_of("clip.mkv", false), VIDEO);
        assert_eq!(kind_of("noext", false), OTHER);
        assert_eq!(kind_of("trailingdot.", false), OTHER);
        assert_eq!(kind_of("pics.jpg", true), FOLDER);
        assert_eq!(kind_of("x.verylongext", false), OTHER);
    }
}
