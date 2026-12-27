//! Short texts that tell whether something is still the same.

use oc_model::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::MetadataExt, path::Path};

fn digest(of: &impl Serialize) -> String {
    let text = serde_json::to_vec(of).expect("numbers and texts can be written");
    let hash = Sha256::digest(text);
    hash[..12].iter().map(|b| format!("{b:02x}")).collect()
}

/// What a program is started with. Values of environment variables are only in the digest, not to be read from it.
pub fn settings(b: &BottleFile, p: &ProgramEntry) -> String {
    let mut dlls: Vec<&str> = b.added_dlls(p.id).collect();
    dlls.sort_unstable();
    let bottle = (b.high_resolution, b.fast_sync, &b.language, &b.folders);
    digest(&(&p.args, &p.work_dir, &p.settings, bottle, dlls))
}

/// The engine, the program, and the DLLs beside it, which are its real code more often than not. By size and time: nobody
/// should wait for gigabytes to be read. The program may write other files as it likes.
pub(crate) fn files(engine: &EngineId, program: Option<&Path>) -> String {
    let folder = program.and_then(Path::parent);
    let entries = folder
        .and_then(|f| fs::read_dir(f).ok())
        .into_iter()
        .flatten()
        .flatten();
    let mut found: Vec<(String, u64, i64)> = entries
        .filter(|e| {
            let path = e.path();
            Some(path.as_path()) == program || path.extension().is_some_and(|x| x.eq_ignore_ascii_case("dll"))
        })
        .filter_map(|e| {
            let data = e.metadata().ok()?;
            Some((e.file_name().to_string_lossy().into_owned(), data.len(), data.mtime()))
        })
        .collect();
    found.sort();
    digest(&(&engine.0, found))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_of_what_counts_is_noticed() {
        let (mut b, p) = (oc_testkit::bottle("A"), oc_testkit::program("A", r"C:\a.exe"));
        let before = settings(&b, &p);
        b.high_resolution = !b.high_resolution;
        assert_ne!(settings(&b, &p), before);
        b.high_resolution = !b.high_resolution;
        assert_eq!(settings(&b, &p), before);
        let mut q = p.clone();
        q.name = "B".into();
        q.fixes = vec![FixId::StandardSync];
        assert_eq!(settings(&b, &q), before);
        q.settings.graphics = Graphics::Compatible;
        assert_ne!(settings(&b, &q), before);
    }

    #[test]
    fn saves_beside_a_program_are_none_of_its_code() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("a.exe");
        fs::write(&program, "one").unwrap();
        let engine = oc_testkit::engine_id();
        let before = files(&engine, Some(&program));
        fs::write(dir.path().join("save.dat"), "x").unwrap();
        assert_eq!(files(&engine, Some(&program)), before);
        fs::write(dir.path().join("Engine.DLL"), "x").unwrap();
        let with_dll = files(&engine, Some(&program));
        assert_ne!(with_dll, before);
        fs::write(&program, "another").unwrap();
        assert_ne!(files(&engine, Some(&program)), with_dll);
    }
}
