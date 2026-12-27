//! Zips made by hand, so that they can say what no honest tool writes, and a way to see every change to a folder.

use oc_model::*;
pub use oc_testkit::inspection;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One stored entry of a zip.
#[derive(Clone, Default)]
pub struct Entry {
    pub name: Vec<u8>,
    pub data: Vec<u8>,
    /// Unix mode with its type bits.
    pub mode: u32,
    pub flags: u16,
    pub extra: Vec<u8>,
    /// The size to claim instead of the real one.
    pub claim: Option<u32>,
    /// Sizes in a data descriptor behind the data, zeros in the local header.
    pub descriptor: bool,
    /// Sizes and offset in the zip64 extra field.
    pub zip64: bool,
}

pub fn file(name: impl AsRef<[u8]>, data: &str) -> Entry {
    Entry {
        name: name.as_ref().to_vec(),
        data: data.into(),
        ..Entry::default()
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |c, _| {
            if c & 1 == 1 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 }
        })
    })
}

pub fn zip(entries: &[Entry]) -> Vec<u8> {
    let (mut out, mut central) = (vec![], vec![]);
    let (u16s, u32s) = (|v: usize| (v as u16).to_le_bytes(), |v: u32| v.to_le_bytes());
    for e in entries {
        let offset = out.len();
        let crc = crc32(&e.data);
        let flags = e.flags | if e.descriptor { 8 } else { 0 };
        let size = e.data.len() as u32;
        let claim = e.claim.unwrap_or(size);
        let wide = |values: &[u64]| {
            let body: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            [&u16s(1)[..], &u16s(body.len()), &body].concat()
        };
        let header = |start: &[u8], extra: Vec<u8>, sizes: [u32; 3], out: &mut Vec<u8>, end: &[u8]| {
            out.extend_from_slice(start);
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&[0; 6]); // stored, no date
            sizes.iter().for_each(|v| out.extend_from_slice(&u32s(*v)));
            out.extend_from_slice(&u16s(e.name.len()));
            out.extend_from_slice(&u16s(extra.len()));
            out.extend_from_slice(end);
            out.extend_from_slice(&e.name);
            out.extend_from_slice(&extra);
        };
        let (mut local_extra, mut central_extra) = (e.extra.clone(), e.extra.clone());
        let (mut local, mut listed) = ([crc, size, claim], [crc, size, claim]);
        let mut listed_offset = offset as u32;
        if e.descriptor {
            local = [0; 3];
        }
        if e.zip64 {
            local_extra.extend(wide(&[claim.into(), size.into()]));
            central_extra.extend(wide(&[claim.into(), size.into(), offset as u64]));
            local[1..].fill(u32::MAX);
            listed[1..].fill(u32::MAX);
            listed_offset = u32::MAX;
        }
        header(b"PK\x03\x04\x2d\0", local_extra, local, &mut out, &[]);
        out.extend_from_slice(&e.data);
        if e.descriptor {
            out.extend_from_slice(b"PK\x07\x08");
            [crc, size, claim].iter().for_each(|v| out.extend_from_slice(&u32s(*v)));
        }
        let end = [&[0; 6][..], &u32s(e.mode << 16), &u32s(listed_offset)].concat();
        header(b"PK\x01\x02\x2d\x03\x2d\0", central_extra, listed, &mut central, &end);
    }
    let (start, size) = (out.len() as u32, central.len() as u32);
    out.extend_from_slice(&central);
    if entries.len() >= 0xffff || entries.iter().any(|e| e.zip64) {
        let record = out.len() as u64;
        let count = (entries.len() as u64).to_le_bytes();
        out.extend_from_slice(b"PK\x06\x06");
        out.extend_from_slice(&44u64.to_le_bytes());
        out.extend_from_slice(&[45, 3, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(
            &[
                count,
                count,
                u64::from(size).to_le_bytes(),
                u64::from(start).to_le_bytes(),
            ]
            .concat(),
        );
        out.extend_from_slice(b"PK\x06\x07\0\0\0\0");
        out.extend_from_slice(&record.to_le_bytes());
        out.extend_from_slice(&u32s(1));
    }
    let count = u16s(entries.len().min(0xffff));
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&[&count[..], &count, &u32s(size), &u32s(start), &[0, 0]].concat());
    out
}

/// Every path below `dir` with type, permissions and content.
pub fn listing(dir: &Path) -> BTreeMap<PathBuf, String> {
    fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<PathBuf, String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let about = fs::symlink_metadata(&path).unwrap();
            let mode = about.permissions().mode() & 0o7777;
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            if about.is_dir() {
                found.insert(relative, format!("folder {mode:o}"));
                walk(root, &path, found);
            } else if about.is_symlink() {
                found.insert(relative, format!("link {}", fs::read_link(&path).unwrap().display()));
            } else {
                let start: String = if about.size() < 1000 {
                    String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned()
                } else {
                    format!("{} bytes", about.size())
                };
                found.insert(relative, format!("file {mode:o} {start}"));
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, dir, &mut found);
    found
}

pub fn program() -> FileKind {
    FileKind::Program(oc_testkit::pe_info())
}

/// Remembers what was reported, and cancels at the report with this number if there is one.
#[derive(Default)]
pub struct Watch {
    pub reports: Mutex<Vec<(Step, u64, Option<u64>)>>,
    pub cancel_at: Option<usize>,
    pub cancel: CancelToken,
}

impl Progress for Watch {
    fn report(&self, step: Step, done: u64, total: Option<u64>) {
        let mut reports = self.reports.lock().unwrap();
        reports.push((step, done, total));
        if self.cancel_at == Some(reports.len()) {
            self.cancel.cancel();
        }
    }
}
