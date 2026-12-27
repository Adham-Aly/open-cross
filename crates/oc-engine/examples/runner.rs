//! `oc-runner.exe` on the real engine, without any window: what it reports of each kind of program. Not part of `cargo test`.
//!
//!     win/build.sh
//!     tools/slot.sh engine <target>/debug/examples/runner <folder with a ready engine> .build/win

mod shared;

use oc_engine::{Mach9, engine_id, server_base};
use oc_model::*;
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

const SETUP: &str = r#""C:\opencross\fx-setup.exe" --nothing --silent "#;

struct Bench {
    engine: Mach9,
    bottle: BottleFile,
    tree: PathBuf,
}

/// What a run left: the runner's own exit code, its words and its report.
struct Done {
    exit: i32,
    output: String,
    report: Option<Vec<Value>>,
}

impl Bench {
    fn new(home: &Path, programs: &Path) -> Self {
        let layout = shared::layout(home);
        let engine = Mach9::new(layout.clone(), engine_id(), server_base());
        let bottle = shared::bottle(&layout, &engine, "Runner");
        let tree = layout.tree(bottle.id, 1);
        let own = tree.join("drive_c/opencross");
        for (from, to) in [
            ("oc-runner.exe", "oc-runner.exe"),
            ("x86/fx-setup.exe", "fx-setup.exe"),
            ("x86/fx-crash.exe", "fx-crash.exe"),
            ("x64/fx-hello.msi", "fx-hello.msi"),
        ] {
            fs::copy(programs.join(from), own.join(to)).unwrap();
        }
        let b = Self { engine, bottle, tree };
        b.engine.apply_settings(&b.bottle, 1).unwrap();
        // No Mac window can open.
        let key = r"HKCU\Software\Wine\Drivers";
        b.command(&["reg", "add", key, "/v", "Graphics", "/d", "null", "/f"]);
        b.stop();
        b
    }
    fn command(&self, args: &[&str]) -> RunOutput {
        shared::command(&self.engine, &self.bottle, args)
    }
    fn stop(&self) {
        shared::stop(&self.engine, &self.tree);
    }
    fn file(&self, name: &str) -> PathBuf {
        self.tree.join("drive_c/opencross").join(name)
    }
    fn job(&self, text: &[u8], switches: &[&str]) -> Done {
        fs::write(self.file("job.txt"), text).unwrap();
        self.run(&[&[r"C:\opencross\job.txt"], switches].concat())
    }
    fn run(&self, args: &[&str]) -> Done {
        let _ = fs::remove_file(self.file("report.jsonl"));
        let done = self.command(&[&[r"C:\opencross\oc-runner.exe"], args].concat());
        let lines = |text: String| text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        Done {
            exit: done.exit,
            output: done.output,
            report: fs::read_to_string(self.file("report.jsonl")).ok().map(lines),
        }
    }
    /// Every case that runs at all: the main process ends with `code`, the others with `others`, in any order.
    fn check(&self, name: &str, command: &str, code: u32, others: &[u32]) {
        let output = self.check_with(&[], name, command, code, others);
        assert!(!output.contains("oc-runner:"), "{output}");
    }
    /// The same for an installer that is told that Windows is x64, unless `not_told` says why it cannot be.
    fn check_as_x64(&self, name: &str, command: &str, code: u32, others: &[u32], not_told: Option<&str>) {
        let output = self.check_with(&["--as-x64"], &format!("as x64, {name}"), command, code, others);
        assert_eq!(output.contains("oc-runner:"), not_told.is_some(), "{output}");
        assert!(output.contains(not_told.unwrap_or_default()), "{output}");
    }
    fn check_with(&self, switches: &[&str], name: &str, command: &str, code: u32, others: &[u32]) -> String {
        let begun = Instant::now();
        let job = format!("C:\\opencross\n{command}\nC:\\opencross\\report.jsonl\n");
        let done = self.job(job.as_bytes(), switches);
        println!("{name}: {:.1} s", begun.elapsed().as_secs_f64());
        let report = done.report.unwrap();
        let of = |ev: &str| report.iter().filter(|l| l["ev"] == ev).collect::<Vec<_>>();
        assert_eq!(done.exit, 0, "{report:?}");
        assert_eq!(report[0]["ev"], "start", "{report:?}");
        let end = report.last().unwrap();
        assert_eq!((&end["ev"], &end["code"]), (&"end".into(), &code.into()), "{report:?}");
        // Whatever begins also ends, once.
        let pids = |lines: Vec<&Value>| {
            let mut pids: Vec<_> = lines.iter().map(|l| l["pid"].as_u64().unwrap()).collect();
            pids.sort_unstable();
            pids
        };
        assert_eq!(pids([of("start"), of("new")].concat()), pids(of("exit")), "{report:?}");
        // The name can be missing when a process is new, and comes later.
        let alive = of("alive").into_iter().flat_map(|l| l["procs"].as_array().unwrap());
        let named: Vec<_> = [of("start"), of("new"), alive.collect()].concat();
        let own = |pid: &Value| {
            let is_ours = |l: &Value| l["image"].as_str().is_some_and(|i| i.contains("fx-"));
            named.iter().any(|l| l["pid"] == *pid && is_ours(l))
        };
        let ended = of("exit");
        let (main, rest): (Vec<_>, Vec<_>) = ended.into_iter().partition(|l| l["main"] == true);
        assert_eq!((main.len(), &main[0]["code"]), (1, &code.into()), "{report:?}");
        // Wine's own, such as its desktop, come and go too.
        let mut codes: Vec<_> = rest
            .iter()
            .filter(|l| own(&l["pid"]))
            .map(|l| l["code"].as_u64().unwrap() as u32)
            .collect();
        codes.sort_unstable();
        assert_eq!(codes, others, "{report:?}");
        done.output
    }
    fn not_started(&self, name: &str, folder: &str, command: &str, error: u32) {
        let job = format!("{folder}\n{command}\nC:\\opencross\\report.jsonl\n");
        for switches in [&[][..], &["--as-x64"]] {
            let done = self.job(job.as_bytes(), switches);
            let report = done.report.unwrap();
            assert_eq!((done.exit, report.len()), (1, 1), "{report:?}");
            assert_eq!(
                (&report[0]["ev"], &report[0]["error"]),
                (&"failed".into(), &error.into())
            );
        }
        println!("{name}");
    }
}

fn main() {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [home, programs] = &args[..] else {
        eprintln!("usage: runner <folder with a ready engine> <folder of the Windows programs>");
        std::process::exit(64);
    };
    let b = Bench::new(home, programs);
    let setup = |more: &str| format!("{SETUP}{more}");

    // The desktop's process starts in the first case, and is there already in the second.
    b.check("normal, new session", &setup(""), 0, &[]);
    b.check("normal", &setup(""), 0, &[]);
    b.check("3010", &setup("--exit 3010"), 3010, &[]);
    b.check("minus one", &setup("--exit -1"), u32::MAX, &[]);
    b.check("child", &setup("--child 2500"), 0, &[7]);
    b.check("grandchild", &setup("--child 500 --grandchild 2500"), 0, &[7, 8]);
    b.check("child in a job", &setup("--child 1500 --child-in-job"), 0, &[7]);
    b.check(
        "child outside the job",
        &setup("--child 1500 --child-outside-job"),
        0,
        &[7],
    );
    b.check(
        "grandchild outside the job",
        &setup("--child 500 --grandchild 2500 --child-outside-job"),
        0,
        &[7, 8],
    );
    b.check("handover, waits", &setup("--handover wait --exit 5"), 5, &[5]);
    b.check("handover, leaves", &setup("--handover leave --exit 5"), 5, &[5]);
    b.check("crash", r#""C:\opencross\fx-crash.exe""#, 0xc000_0005, &[]);
    // Enough for every process ID to be used again, also that of the program which started Windows' services: they are no
    // children of ours, and never end.
    let many = r"C:\windows\system32\cmd.exe /c for /L %i in (1,1,600) do @C:\windows\system32\cmd.exe /c exit 0";
    b.check("many processes", many, 0, &[]);
    b.check(
        "launch now",
        r#""C:\opencross\fx-setup.exe" --silent --launch --program-args "--close-after 2500""#,
        0,
        &[0],
    );
    b.check(
        "msi",
        r#"msiexec /i "C:\opencross\fx-hello.msi" /quiet /norestart"#,
        0,
        &[],
    );

    as_x64(&b);

    b.not_started("no such file", "C:\\", r#""C:\opencross\nothing-there.exe""#, 2);
    b.not_started("no program", "C:\\", r#""C:\opencross\job.txt""#, 193);
    b.not_started("no such folder", r"C:\not there", SETUP, 267);

    let own = b.file("Übung mit Leer zeichen äöüß 日本");
    fs::create_dir(&own).unwrap();
    fs::copy(b.file("fx-setup.exe"), own.join("fx-Größe 1.exe")).unwrap();
    let folder = r"C:\opencross\Übung mit Leer zeichen äöüß 日本";
    let job = format!("{folder}\n\"{folder}\\fx-Größe 1.exe\" --nothing --silent\nC:\\opencross\\report.jsonl\n");
    let done = b.job(job.as_bytes(), &[]);
    let report = done.report.unwrap();
    assert_eq!(report[0]["image"], format!("{folder}\\fx-Größe 1.exe"));
    assert_eq!(report.last().unwrap()["ev"], "end");
    println!("other letters");

    for (job, message) in [
        (&b"C:\\\nonly two\n"[..], "three lines"),
        (b"", "wrong size"),
        (b"a\r\nb\r\nc\r\n", "wrong character"),
        (b"\xef\xbb\xbfa\nb\nc\n", "byte order mark"),
        (b"a\nb\nc\nd\n", "more than three lines"),
        (b"\xff\nb\nc\n", "not UTF-8"),
        (b"C:\\\ncmd\nC:\\no\\report\n", "cannot create the report"),
    ] {
        let done = b.job(job, &[]);
        assert!(
            done.exit == 2 && done.report.is_none() && done.output.contains(message),
            "{message}: {}",
            done.output
        );
    }
    let done = b.run(&[r"C:\opencross\none.txt"]);
    assert!(done.exit == 2 && done.output.contains("cannot open the job file"));
    let done = b.run(&[r"C:\opencross\job.txt", "--as-arm"]);
    assert!(done.exit == 2 && done.output.contains("usage"));
    println!("bad job files");

    killed(&b, &setup("--hang start"));
    fs::remove_dir_all(b.tree.parent().and_then(Path::parent).unwrap()).unwrap();
    println!("all passed");
}

/// `--as-x64`, with an installer that refuses to run elsewhere, as Inno Setup's do.
fn as_x64(b: &Bench) {
    let setup = |more: &str| format!("{SETUP}--only-x64 {more}");
    b.check("only for x64", &setup(""), 1, &[]);
    b.check("only for x64, handover", &setup("--handover wait"), 1, &[1]);
    // Wine's desktop starts in between.
    b.stop();
    b.check_as_x64("handover, new session", &setup("--handover wait"), 0, &[0], None);
    b.stop();
    b.check_as_x64("one process, new session", &setup(""), 0, &[], None);
    // The change is made while the program starts, so luck must not decide.
    for _ in 0..10 {
        b.check_as_x64("handover, waits", &setup("--handover wait"), 0, &[0], None);
        b.check_as_x64("handover, leaves", &setup("--handover leave"), 0, &[0], None);
    }
    b.check_as_x64(
        "with children",
        &setup("--handover wait --child 500 --grandchild 2500"),
        0,
        &[0, 7, 8],
        None,
    );
    // Only the first two processes are told.
    let cmd = r"C:\windows\syswow64\cmd.exe /c";
    b.check_as_x64("third process", &format!("{cmd} {cmd} {}", setup("")), 1, &[1], None);
    b.check_as_x64("crash", r#""C:\opencross\fx-crash.exe""#, 0xc000_0005, &[], None);
    b.check_as_x64(
        "64-bit",
        r#"msiexec /i "C:\opencross\fx-hello.msi" /quiet /norestart"#,
        0,
        &[],
        Some("not a 32-bit program"),
    );
}

/// A report that is cut off has only whole lines, and no end.
fn killed(b: &Bench, command: &str) {
    thread::scope(|s| {
        let job = format!("C:\\opencross\n{command}\nC:\\opencross\\report.jsonl\n");
        let running = s.spawn(move || b.job(job.as_bytes(), &[]));
        let end = Instant::now() + Duration::from_secs(60);
        let reported = || fs::read_to_string(b.file("report.jsonl")).is_ok_and(|t| t.contains("start"));
        thread::sleep(Duration::from_secs(1));
        while !reported() && Instant::now() < end {
            thread::sleep(Duration::from_millis(100));
        }
        b.stop();
        let done = running.join().unwrap();
        let report = done.report.unwrap();
        // The exit code tells nothing: a stopped session ends with 0.
        assert!(report.iter().all(|l| l["ev"] != "end"), "{report:?}");
    });
    println!("killed");
}
