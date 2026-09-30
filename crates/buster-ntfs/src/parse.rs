//! NTFS MFT file-record parsing (ADR 0.1, D1b). Pure functions, no I/O.
//! Only the attributes Buster needs are decoded: $STANDARD_INFORMATION, $FILE_NAME, unnamed $DATA, and (for the
//! $MFT record itself) the $DATA run list.

const ATTR_STD_INFO: u32 = 0x10;
const ATTR_ATTR_LIST: u32 = 0x20;
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_END: u32 = 0xFFFF_FFFF;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

#[derive(Debug, Clone, PartialEq)]
pub struct Name {
    pub parent: u64,
    /// 0 POSIX, 1 Win32, 2 DOS, 3 Win32+DOS
    pub ns: u8,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub index: u64,
    /// Non-zero for extension records: MFT index of the base record they belong to.
    pub base: u64,
    pub is_dir: bool,
    pub attrs: u32,
    pub ctime: u64,
    pub mtime: u64,
    pub size: Option<u64>,
    pub names: Vec<Name>,
    /// $ATTRIBUTE_LIST present: names/size may live in extension records.
    pub has_attr_list: bool,
    /// Extension record numbers listed in a resident $ATTRIBUTE_LIST (empty if non-resident).
    pub ext_refs: Vec<u64>,
}

impl Parsed {
    /// Fold an extension record's names, size and (if still missing) std-info into this base record.
    pub fn merge_extension(&mut self, e: Parsed) {
        self.names.extend(e.names);
        if self.size.is_none() {
            self.size = e.size;
        }
    }
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// Undo the update-sequence-array protection. Tolerant: a sector whose tail does not equal the USN is left
/// untouched when `strict` is false (some APIs return records with fixups already applied).
pub fn apply_fixups(rec: &mut [u8], strict: bool) -> bool {
    let (Some(off), Some(cnt)) = (u16_at(rec, 4), u16_at(rec, 6)) else {
        return false;
    };
    let (off, cnt) = (off as usize, cnt as usize);
    if cnt < 2 || off + cnt * 2 > rec.len() || rec.len() < (cnt - 1) * 512 {
        return false;
    }
    let usn = [rec[off], rec[off + 1]];
    for i in 1..cnt {
        let end = i * 512;
        if rec[end - 2..end] != usn {
            if strict {
                return false;
            }
            continue;
        }
        rec[end - 2] = rec[off + i * 2];
        rec[end - 1] = rec[off + i * 2 + 1];
    }
    true
}

/// Parse one file record (already fixed up). Returns None for unused, non-FILE or corrupt records.
pub fn parse_record(rec: &[u8], index: u64) -> Option<Parsed> {
    if rec.get(0..4)? != b"FILE" {
        return None;
    }
    let flags = u16_at(rec, 0x16)?;
    if flags & 1 == 0 {
        return None;
    }
    let used = (u32_at(rec, 0x18)? as usize).min(rec.len());
    let base = u64_at(rec, 0x20)? & 0x0000_FFFF_FFFF_FFFF;
    let mut p = Parsed {
        index,
        base,
        is_dir: flags & 2 != 0,
        ..Default::default()
    };
    let mut off = u16_at(rec, 0x14)? as usize;
    while off + 8 <= used {
        let ty = u32_at(rec, off)?;
        if ty == ATTR_END {
            break;
        }
        let len = u32_at(rec, off + 4)? as usize;
        if len < 16 || off + len > used {
            break;
        }
        let a = &rec[off..off + len];
        let nonres = a[8] != 0;
        let name_len = a[9];
        match ty {
            ATTR_STD_INFO if !nonres => {
                let v = resident(a)?;
                p.ctime = u64_at(v, 0).unwrap_or(0);
                p.mtime = u64_at(v, 8).unwrap_or(0);
                p.attrs = u32_at(v, 0x20).unwrap_or(0);
            }
            ATTR_ATTR_LIST => {
                p.has_attr_list = true;
                if !nonres {
                    let v = resident(a)?;
                    let mut o = 0;
                    while o + 26 <= v.len() {
                        let rl = u16_at(v, o + 4)? as usize;
                        let r = u64_at(v, o + 16)? & 0x0000_FFFF_FFFF_FFFF;
                        if r != index && !p.ext_refs.contains(&r) {
                            p.ext_refs.push(r);
                        }
                        if rl < 26 {
                            break;
                        }
                        o += rl;
                    }
                }
            }
            ATTR_FILE_NAME if !nonres => {
                let v = resident(a)?;
                let n = *v.get(0x40)? as usize;
                let ns = *v.get(0x41)?;
                let raw = v.get(0x42..0x42 + n * 2)?;
                let units: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                p.names.push(Name {
                    parent: u64_at(v, 0)? & 0x0000_FFFF_FFFF_FFFF,
                    ns,
                    name: String::from_utf16_lossy(&units),
                });
            }
            ATTR_DATA if name_len == 0 => {
                if nonres {
                    if u64_at(a, 0x10)? == 0 {
                        p.size = Some(u64_at(a, 0x30)?);
                    }
                } else {
                    p.size = Some(u32_at(a, 0x10)? as u64);
                }
            }
            _ => {}
        }
        off += len;
    }
    if p.is_dir {
        p.attrs |= FILE_ATTRIBUTE_DIRECTORY;
    }
    pick_names(&mut p.names);
    Some(p)
}

fn resident(a: &[u8]) -> Option<&[u8]> {
    let len = u32_at(a, 0x10)? as usize;
    let off = u16_at(a, 0x14)? as usize;
    a.get(off..off + len)
}

/// Drop DOS (8.3) names when a longer name exists for the same parent; keep a lone DOS name.
pub fn pick_names(names: &mut Vec<Name>) {
    let snapshot = names.clone();
    names.retain(|n| n.ns != 2 || !snapshot.iter().any(|o| o.parent == n.parent && o.ns != 2));
}

/// Non-resident unnamed $DATA run list of the $MFT record: (start_lcn, length_in_clusters) pairs, plus real size.
pub fn mft_runs(rec: &[u8]) -> Option<(Vec<(u64, u64)>, u64)> {
    if rec.get(0..4)? != b"FILE" {
        return None;
    }
    let used = (u32_at(rec, 0x18)? as usize).min(rec.len());
    let mut off = u16_at(rec, 0x14)? as usize;
    while off + 8 <= used {
        let ty = u32_at(rec, off)?;
        if ty == ATTR_END {
            break;
        }
        let len = u32_at(rec, off + 4)? as usize;
        if len < 16 || off + len > used {
            break;
        }
        let a = &rec[off..off + len];
        if ty == ATTR_DATA && a[9] == 0 && a[8] != 0 {
            let real = u64_at(a, 0x30)?;
            let ro = u16_at(a, 0x20)? as usize;
            return Some((decode_runs(a.get(ro..)?)?, real));
        }
        off += len;
    }
    None
}

pub fn decode_runs(mut b: &[u8]) -> Option<Vec<(u64, u64)>> {
    let mut out = Vec::new();
    let mut lcn: i64 = 0;
    while let Some(&h) = b.first() {
        if h == 0 {
            break;
        }
        let (ln, on) = ((h & 0xF) as usize, (h >> 4) as usize);
        if ln == 0 || ln > 8 || on > 8 || b.len() < 1 + ln + on {
            return None;
        }
        let mut len = 0u64;
        for i in 0..ln {
            len |= (b[1 + i] as u64) << (8 * i);
        }
        if on == 0 {
            return None; // sparse run: not valid for $MFT
        }
        let mut delta = 0i64;
        for i in 0..on {
            delta |= (b[1 + ln + i] as i64) << (8 * i);
        }
        if b[ln + on] & 0x80 != 0 && on < 8 {
            delta |= -1i64 << (8 * on); // sign extend
        }
        lcn += delta;
        out.push((lcn as u64, len));
        b = &b[1 + ln + on..];
    }
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Build a minimal valid 1024-byte file record with the given attributes.
    pub fn record(flags: u16, base: u64, attrs: &[Vec<u8>]) -> Vec<u8> {
        let mut r = vec![0u8; 1024];
        r[0..4].copy_from_slice(b"FILE");
        r[4..6].copy_from_slice(&0x30u16.to_le_bytes()); // usa offset
        r[6..8].copy_from_slice(&3u16.to_le_bytes()); // usa count (1 + 2 sectors)
        r[0x14..0x16].copy_from_slice(&0x38u16.to_le_bytes());
        r[0x16..0x18].copy_from_slice(&flags.to_le_bytes());
        r[0x20..0x28].copy_from_slice(&base.to_le_bytes());
        let mut o = 0x38;
        for a in attrs {
            r[o..o + a.len()].copy_from_slice(a);
            o += a.len();
        }
        r[o..o + 4].copy_from_slice(&ATTR_END.to_le_bytes());
        o += 8;
        r[0x18..0x1C].copy_from_slice(&(o as u32).to_le_bytes());
        r
    }

    fn res_attr(ty: u32, value: &[u8]) -> Vec<u8> {
        let len = (0x18 + value.len() + 7) & !7;
        let mut a = vec![0u8; len];
        a[0..4].copy_from_slice(&ty.to_le_bytes());
        a[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        a[0x10..0x14].copy_from_slice(&(value.len() as u32).to_le_bytes());
        a[0x14..0x16].copy_from_slice(&0x18u16.to_le_bytes());
        a[0x18..0x18 + value.len()].copy_from_slice(value);
        a
    }

    pub fn file_name_attr(parent: u64, ns: u8, name: &str) -> Vec<u8> {
        let u: Vec<u8> = name.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        let mut v = vec![0u8; 0x42 + u.len()];
        v[0..8].copy_from_slice(&parent.to_le_bytes());
        v[0x40] = name.encode_utf16().count() as u8;
        v[0x41] = ns;
        v[0x42..].copy_from_slice(&u);
        res_attr(ATTR_FILE_NAME, &v)
    }

    pub fn std_info_attr(ctime: u64, mtime: u64, attrs: u32) -> Vec<u8> {
        let mut v = vec![0u8; 0x30];
        v[0..8].copy_from_slice(&ctime.to_le_bytes());
        v[8..16].copy_from_slice(&mtime.to_le_bytes());
        v[0x20..0x24].copy_from_slice(&attrs.to_le_bytes());
        res_attr(ATTR_STD_INFO, &v)
    }

    pub fn nonres_data_attr(real: u64) -> Vec<u8> {
        let mut a = vec![0u8; 0x48];
        a[0..4].copy_from_slice(&ATTR_DATA.to_le_bytes());
        a[4..8].copy_from_slice(&0x48u32.to_le_bytes());
        a[8] = 1;
        a[0x30..0x38].copy_from_slice(&real.to_le_bytes());
        a
    }

    #[test]
    fn parses_names_size_times_and_drops_dos_name() {
        let r = record(
            1,
            0,
            &[
                std_info_attr(11, 22, 0x20),
                file_name_attr(0x0001_0000_0000_0005, 2, "REPORT~1.PDF"),
                file_name_attr(5, 1, "Report Final.pdf"),
                nonres_data_attr(12345),
            ],
        );
        let p = parse_record(&r, 99).unwrap();
        assert_eq!(
            (p.ctime, p.mtime, p.attrs, p.size, p.base),
            (11, 22, 0x20, Some(12345), 0)
        );
        assert_eq!(p.names.len(), 1);
        assert_eq!(
            p.names[0],
            Name {
                parent: 5,
                ns: 1,
                name: "Report Final.pdf".into()
            }
        );
        assert!(!p.is_dir);
    }

    #[test]
    fn lone_dos_name_kept_dir_flag_and_unused_skipped() {
        let d = record(3, 0, &[file_name_attr(5, 2, "DOCUME~1")]);
        let p = parse_record(&d, 1).unwrap();
        assert!(p.is_dir && p.attrs & FILE_ATTRIBUTE_DIRECTORY != 0);
        assert_eq!(p.names.len(), 1);
        assert!(parse_record(&record(0, 0, &[]), 1).is_none());
    }

    #[test]
    fn extension_record_reports_base_and_garbage_does_not_panic() {
        let e = record(1, 0x0002_0000_0000_0040, &[file_name_attr(5, 1, "x")]);
        assert_eq!(parse_record(&e, 7).unwrap().base, 0x40);
        let mut junk = record(1, 0, &[file_name_attr(5, 1, "x")]);
        junk[0x38 + 4..0x38 + 8].copy_from_slice(&0xFFFF_FF00u32.to_le_bytes());
        let _ = parse_record(&junk, 1);
        assert!(parse_record(&[1, 2, 3], 1).is_none());
    }

    #[test]
    fn fixups_restore_sector_tails() {
        let mut r = record(1, 0, &[]);
        r[0x30..0x32].copy_from_slice(&[0xAB, 0xCD]); // USN
        r[0x32..0x34].copy_from_slice(&[1, 2]); // sector 1 original tail
        r[0x34..0x36].copy_from_slice(&[3, 4]);
        r[510..512].copy_from_slice(&[0xAB, 0xCD]);
        r[1022..1024].copy_from_slice(&[0xAB, 0xCD]);
        assert!(apply_fixups(&mut r, true));
        assert_eq!(&r[510..512], &[1, 2]);
        assert_eq!(&r[1022..1024], &[3, 4]);
        let mut bad = record(1, 0, &[]);
        bad[510..512].copy_from_slice(&[9, 9]);
        assert!(!apply_fixups(&mut bad, true));
    }

    #[test]
    fn run_list_with_negative_delta() {
        // run1: len 0x10 at lcn 0x1000 ; run2: len 0x20 at lcn 0x1000 - 0x100 = 0xF00
        let b = [0x21, 0x10, 0x00, 0x10, 0x21, 0x20, 0x00, 0xFF, 0x00];
        assert_eq!(
            decode_runs(&b).unwrap(),
            vec![(0x1000, 0x10), (0xF00, 0x20)]
        );
    }
}
