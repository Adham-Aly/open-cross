use super::*;
use crate::tests::{Sample, sample};
use std::{collections::BTreeMap, os::unix::fs::PermissionsExt, sync::Mutex};

/// Answers from memory and notes what was asked for.
struct Files<'a> {
    l: &'a Layout,
    fail: Option<Code>,
    asked: Mutex<Vec<String>>,
}
impl Files<'_> {
    fn store(&self, d: &Download, how: String, content: &[u8]) -> Result<PathBuf> {
        self.asked.lock().unwrap().push(how);
        if let Some(code) = self.fail {
            return Err(OcError::new(code, "asked to fail"));
        }
        let file = self.l.archive(&d.sha256, &d.file_name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, content).unwrap();
        Ok(file)
    }
}
impl Fetcher for Files<'_> {
    fn fetch(&self, d: &Download, p: &dyn Progress, _: &CancelToken) -> Result<PathBuf> {
        p.report(Step::Downloading, d.size, Some(d.size));
        self.store(d, format!("fetch {}", d.file_name), b"fetched")
    }
    fn import(&self, d: &Download, file: &Path) -> Result<PathBuf> {
        let content = fs::read(file).unwrap();
        self.store(
            d,
            format!("import {}", file.file_name().unwrap().to_str().unwrap()),
            &content,
        )
    }
}

#[derive(Default)]
struct Reports(Mutex<Vec<(Step, u64, Option<u64>)>>);
impl Progress for Reports {
    fn report(&self, step: Step, done: u64, total: Option<u64>) {
        self.0.lock().unwrap().push((step, done, total));
    }
}

fn files(s: &Sample) -> Files<'_> {
    Files {
        l: &s.l,
        fail: None,
        asked: Mutex::default(),
    }
}

fn get_all(f: &Files<'_>, local: Option<&Path>, p: &dyn Progress) -> Result<Vec<PathBuf>> {
    get(f, &this_macs().archive, &downloads(), local, p, &CancelToken::default())
}

const ENGINE: &str = "wine-v0.9.0-rc.1-macos-arm64.tar.xz";
const GECKO: [&str; 2] = ["wine-gecko-2.47.4-x86.msi", "wine-gecko-2.47.4-x86_64.msi"];

#[test]
fn three_downloads_are_one_progress() {
    let s = sample();
    let (f, p) = (files(&s), Reports::default());
    get_all(&f, None, &p).unwrap();
    let total = Some(294_848_608);
    assert_eq!(
        *p.0.lock().unwrap(),
        [
            (Step::Downloading, 185_761_888, total),
            (Step::Downloading, 240_949_856, total),
            (Step::Downloading, 294_848_608, total),
        ]
    );
}

#[test]
fn local_files_come_first() {
    let s = sample();
    let folder = s.l.home.join("saved");
    fs::create_dir_all(&folder).unwrap();
    let ask = |local: &Path| {
        let f = files(&s);
        let result = get_all(&f, Some(local), &Reports::default());
        (result.map(drop).map_err(|e| e.code), f.asked.into_inner().unwrap())
    };
    assert_eq!(ask(&folder), (Err(Code::NotFound), vec![]));
    fs::write(folder.join(ENGINE), "engine").unwrap();
    let fetched = GECKO.map(|name| format!("fetch {name}"));
    let expected = vec![format!("import {ENGINE}"), fetched[0].clone(), fetched[1].clone()];
    assert_eq!(ask(&folder), (Ok(()), expected));
    let renamed = folder.join("my engine");
    fs::write(&renamed, "engine").unwrap();
    assert_eq!(
        ask(&renamed),
        (
            Ok(()),
            vec!["import my engine".into(), fetched[0].clone(), fetched[1].clone()]
        )
    );
    for name in GECKO {
        fs::write(folder.join(name), "gecko").unwrap();
    }
    let all = [ENGINE, GECKO[0], GECKO[1]].map(|name| format!("import {name}"));
    assert_eq!(ask(&folder), (Ok(()), all.into()));
}

/// When only the template is gone, neither the engine nor its file is needed.
#[test]
fn a_repair_asks_only_for_what_it_needs() {
    let s = sample();
    let folder = s.l.home.join("saved");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(GECKO[0]), "gecko").unwrap();
    let f = files(&s);
    get(
        &f,
        &this_macs().archive,
        &this_macs().gecko.packages().map(Download::clone),
        Some(&folder),
        &Reports::default(),
        &CancelToken::default(),
    )
    .unwrap();
    let expected = [format!("import {}", GECKO[0]), format!("fetch {}", GECKO[1])];
    assert_eq!(f.asked.into_inner().unwrap(), expected);
}

#[test]
fn two_at_once_take_turns() {
    let s = sample();
    let cancel = CancelToken::default();
    let turn = take_turn(&s.l, &cancel).unwrap();
    thread::scope(|scope| {
        let second = scope.spawn(|| take_turn(&s.l, &cancel).map(drop));
        thread::sleep(Duration::from_millis(300));
        assert!(!second.is_finished());
        drop(turn);
        second.join().unwrap().unwrap();
    });
    let _turn = take_turn(&s.l, &cancel).unwrap();
    cancel.cancel();
    assert_eq!(take_turn(&s.l, &cancel).unwrap_err().code, Code::Cancelled);
}

#[test]
fn failures_get_the_words_of_the_engine() {
    let s = sample();
    for (from, to) in [
        (Code::DownloadFailed, Code::EngineDownload),
        (Code::HashMismatch, Code::EngineDamaged),
        (Code::DiskFull, Code::DiskFull),
        (Code::Cancelled, Code::Cancelled),
    ] {
        let mut f = files(&s);
        f.fail = Some(from);
        let e = get_all(&f, None, &Reports::default()).unwrap_err();
        assert_eq!(e.code, to);
    }
}

#[test]
fn an_archive_is_unpacked_without_marks() {
    let s = sample();
    let source = s.l.home.join("source");
    fs::create_dir_all(source.join("wine/Übung")).unwrap();
    fs::write(source.join("wine/Übung/tool"), "x").unwrap();
    fs::set_permissions(source.join("wine/Übung/tool"), fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("Übung/tool", source.join("wine/link")).unwrap();
    let archive = s.l.home.join("a.tar.xz");
    let run = |program: &str, args: &[&Path]| {
        assert!(Command::new(program).args(args).status().unwrap().success());
    };
    let p = Path::new;
    run("/usr/bin/tar", &[p("-cJf"), &archive, p("-C"), &source, p("wine")]);
    let mark = p("0083;00000000;Browser;");
    run("/usr/bin/xattr", &[p("-w"), p("com.apple.quarantine"), mark, &archive]);

    let into = s.l.home.join("into");
    fs::create_dir(&into).unwrap();
    let reports = Reports::default();
    unpack(&archive, &into, &reports, &CancelToken::default()).unwrap();
    assert_eq!(fs::read_to_string(into.join("wine/link")).unwrap(), "x");
    let mode = fs::metadata(into.join("wine/link")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
    let marks = Command::new("/usr/bin/xattr")
        .arg("-r")
        .arg(into.join("wine"))
        .output()
        .unwrap();
    assert!(marks.status.success() && !String::from_utf8_lossy(&marks.stdout).contains("quarantine"));
    assert!(reports.0.lock().unwrap().iter().all(|r| r.0 == Step::Unpacking));

    let cancel = CancelToken::default();
    cancel.cancel();
    let e = unpack(&archive, &into, &reports, &cancel).unwrap_err();
    assert_eq!(e.code, Code::Cancelled);

    let broken = s.l.home.join("broken");
    fs::write(&broken, &fs::read(&archive).unwrap()[..100]).unwrap();
    let e = unpack(&broken, &into, &reports, &CancelToken::default()).unwrap_err();
    assert_eq!(e.code, Code::EngineDamaged);
}

#[test]
fn a_changed_file_is_not_saved_as_a_copy() {
    let s = sample();
    let folder = s.l.home.join("copy");
    assert_eq!(export(&s.l, &folder).unwrap_err().code, Code::EngineMissing);
    get_all(&files(&s), None, &Reports::default()).unwrap();
    assert_eq!(export(&s.l, &folder).unwrap_err().code, Code::EngineDamaged);
    let names: BTreeMap<_, _> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| (e.unwrap().file_name(), ()))
        .collect();
    assert!(names.is_empty(), "{names:?}");
}

#[test]
fn only_the_right_mark_counts_as_ready() {
    let s = sample();
    assert!(!is_ready(&s.l));
    let ready = s.l.engine_ready(&engine_id());
    fs::create_dir(s.l.template(&engine_id())).unwrap();
    for older in ["an older engine", &this_macs().archive.sha256] {
        fs::write(&ready, older).unwrap();
        assert!(!is_ready(&s.l), "{older}");
    }
    fs::write(&ready, ready_mark()).unwrap();
    assert!(is_ready(&s.l));
    // What a clean-up may take.
    let wine = s.l.engine(&engine_id()).join("wine");
    fs::rename(&wine, wine.with_extension("gone")).unwrap();
    assert!(!is_ready(&s.l));
    fs::rename(wine.with_extension("gone"), &wine).unwrap();
    fs::remove_dir(s.l.template(&engine_id())).unwrap();
    assert!(!is_ready(&s.l));
}

#[test]
fn an_earlier_engine_is_used_until_the_new_one_is_ready() {
    let s = sample();
    let lay_out = |release: &Release| {
        let bin = s.l.engine(&release.id).join("wine/bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("wine"), "").unwrap();
        fs::create_dir_all(s.l.template(&release.id)).unwrap();
        fs::write(s.l.engine_ready(&release.id), mark(release)).unwrap();
    };
    assert_eq!(in_use(&s.l), engine_id(), "nothing is ready");
    let earlier = releases().last().unwrap();
    lay_out(earlier);
    assert_eq!(in_use(&s.l), earlier.id);
    assert!(is_ready_as(&s.l, &earlier.id) && !is_ready(&s.l));
    lay_out(this_macs());
    assert_eq!(in_use(&s.l), engine_id());
}
