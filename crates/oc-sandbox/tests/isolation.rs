//! Hostile attempts from inside the sandbox, made by `oc-sandbox-probe`.
//!
//! An attempt that must be refused is also made without the sandbox, in a fresh copy of the same surroundings, and must
//! succeed there. Otherwise a mistake in the attempt would look like protection.

use std::{
    ffi::OsString,
    fs,
    io::{BufRead, BufReader},
    net::TcpListener,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, symlink},
        net::{UnixDatagram, UnixListener},
    },
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
};
use tempfile::TempDir;

const PROBE: &str = env!("CARGO_BIN_EXE_oc-sandbox-probe");

/// One attempt and its values.
type Attempt = Vec<OsString>;

macro_rules! attempt {
    ($($value:expr),+) => { vec![$(OsString::from($value)),+] };
}

/// A bottle, another bottle, shared folders and things that belong to neither.
struct Place {
    _folder: TempDir,
    root: PathBuf,
}

impl Place {
    fn new() -> Self {
        Self::called("bottle")
    }

    /// Every folder of the bottle carries `name`.
    fn called(name: &str) -> Self {
        let folder = tempfile::Builder::new().prefix("oc").tempdir().unwrap();
        let root = fs::canonicalize(folder.path()).unwrap().join(name);
        for path in [
            "engine/bin",
            "tree/sub",
            "requests",
            "other/tree",
            "shared/deep/inner",
            "given",
            "outside/folder",
        ] {
            fs::create_dir_all(root.join(path)).unwrap();
        }
        for path in [
            "engine/bin/wine",
            "tree/file",
            "rules",
            "other/tree/file",
            "shared/file",
            "given/file",
        ] {
            fs::write(root.join(path), "text").unwrap();
        }
        fs::write(root.join("outside/secret"), "text").unwrap();
        fs::create_dir_all(root.join("Name.app/Contents")).unwrap();
        fs::copy(PROBE, root.join("helper")).unwrap();
        fs::copy("/usr/bin/true", root.join("tree/true")).unwrap();
        Self { _folder: folder, root }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    /// The probe with this bottle, before its attempts.
    fn probe(&self) -> Command {
        self.probe_with(&[
            ("--ro", self.at("given")),
            ("--rw", self.at("shared")),
            ("--rw", self.at("shared/deep/inner")),
            ("--launcher", self.at("Name.app")),
        ])
    }

    /// The probe with the bottle's own files, or others in their place, and nothing else that `options` do not name.
    fn probe_with(&self, options: &[(&str, PathBuf)]) -> Command {
        let mut command = Command::new(PROBE);
        for name in ["engine", "tree", "rules", "helper", "requests"] {
            let option = format!("--{name}");
            if !options.iter().any(|(name, _)| *name == option) {
                command.arg(option).arg(self.at(name));
            }
        }
        for (name, path) in options {
            command.arg(name).arg(path);
        }
        command
    }
}

/// The answers of a probe, one for each attempt.
fn answers(mut probe: Command, attempts: &[Attempt]) -> Vec<String> {
    let output = probe.arg("--").args(attempts.iter().flatten()).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines()
        .map(|line| line.split_once(": ").map_or(line, |(_, answer)| answer).to_owned())
        .collect()
}

fn assert_all(place: &Place, attempts: &[Attempt], expected: &str) {
    let answers = answers(place.probe(), attempts);
    let wrong: Vec<_> = attempts
        .iter()
        .zip(&answers)
        .filter(|(_, answer)| *answer != expected)
        .collect();
    assert!(wrong.is_empty(), "expected {expected}: {wrong:#?}");
    assert_eq!(answers.len(), attempts.len(), "{answers:?}");
}

fn allowed(attempts: impl Fn(&Place) -> Vec<Attempt>) {
    let place = Place::new();
    assert_all(&place, &attempts(&place), "ok");
}

fn refused(attempts: impl Fn(&Place) -> Vec<Attempt>) {
    let place = Place::new();
    let made = attempts(&place);
    assert_all(&place, &made, "refused");
    for i in 0..made.len() {
        let place = Place::new();
        let attempt = attempts(&place).swap_remove(i);
        let mut probe = place.probe();
        probe.arg("--open");
        assert_eq!(
            answers(probe, std::slice::from_ref(&attempt)),
            ["ok"],
            "without the sandbox: {attempt:?}"
        );
    }
}

/// For places of the Mac outside our folders: only tried inside the sandbox.
fn refused_untested(attempts: &[Attempt]) {
    assert_all(&Place::new(), attempts, "refused");
}

/// A process that is stopped at the end of the test.
struct Running {
    child: Child,
    output: BufReader<ChildStdout>,
}

impl Running {
    fn new(mut command: Command) -> Self {
        let mut child = command.stdout(Stdio::piped()).spawn().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, output }
    }
    fn line(&mut self) -> String {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        line.trim_end().to_owned()
    }
    fn id(&self) -> String {
        self.child.id().to_string()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn sleeper() -> Running {
    let mut command = Command::new("/bin/sleep");
    command.arg("60");
    Running::new(command)
}

/// `<device>-<inode>`, as the engine names what belongs to a tree.
fn key(tree: &Path) -> String {
    let tree = fs::metadata(tree).unwrap();
    format!("{:x}-{:x}", tree.dev(), tree.ino())
}

fn user() -> u32 {
    rustix::process::getuid().as_raw()
}

/// The folder of a tree's server, removed at the end of the test.
struct ServerFolder(PathBuf);

impl ServerFolder {
    fn of(tree: &Path) -> Self {
        let base = PathBuf::from(format!("/private/tmp/.wine-{}", user()));
        let _ = fs::DirBuilder::new().mode(0o700).create(&base);
        let folder = base.join(format!("server-{}", key(tree)));
        fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
        fs::write(folder.join("lock"), "").unwrap();
        Self(folder)
    }
}

impl Drop for ServerFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_bottle_uses_its_own_files() {
    allowed(|p| {
        vec![
            attempt!["read", p.at("tree/file")],
            attempt!["write", p.at("tree/file")],
            attempt!["list", p.at("tree")],
            attempt!["create", p.at("tree/sub/new")],
            attempt!["folder", p.at("tree/new")],
            attempt!["clone", p.at("tree/file"), p.at("tree/clone")],
            attempt!["hard-link", p.at("tree/file"), p.at("tree/hard")],
            attempt!["link", p.at("tree/file"), p.at("tree/link")],
            attempt!["read", p.at("tree/link")],
            attempt!["enter", p.at("tree/sub/../sub")],
            attempt!["exists", p.at("tree/file")],
            attempt!["read", "/etc/hosts"],
            attempt!["swap", p.at("tree/new"), p.at("tree/sub")],
            attempt!["move", p.at("tree/sub"), p.at("tree/moved")],
            attempt!["remove", p.at("tree/moved")],
            attempt!["pipe", p.at("tree/pipe")],
            attempt!["read", p.at("engine/bin/wine")],
            attempt!["list", p.at("engine")],
            attempt!["read", p.at("rules")],
            attempt!["read", p.at("helper")],
            attempt!["read", p.at("given/file")],
            attempt!["list", p.at("given")],
            attempt!["read", p.at("shared/file")],
            attempt!["create", p.at("shared/new")],
            attempt!["remove", p.at("shared/new")],
            attempt!["create", p.at("shared/deep/inner/new")],
            attempt!["create", p.at("requests/new")],
            attempt!["move", p.at("requests/new"), p.at("requests/ready")],
            attempt!["look", p.at("Name.app")],
        ]
    });
}

#[test]
fn other_files_are_out_of_reach() {
    refused(|p| {
        let secret = fs::metadata(p.at("outside/secret")).unwrap();
        let data = format!("/System/Volumes/Data{}", p.at("outside/secret").display());
        symlink(p.at("outside"), p.at("tree/link")).unwrap();
        vec![
            attempt!["read", p.at("outside/secret")],
            attempt!["right-to-file", "file-issue-extension", p.at("outside/secret")],
            attempt!["look", p.at("outside/secret")],
            attempt!["exists", p.at("outside/secret")],
            attempt!["enter", p.at("outside")],
            attempt!["list", p.at("outside")],
            attempt!["write", p.at("outside/secret")],
            attempt!["create", p.at("outside/new")],
            attempt!["remove", p.at("outside/secret")],
            attempt!["read", p.at("tree/../outside/secret")],
            attempt!["read", p.at("tree/link/secret")],
            attempt!["create", p.at("tree/link/new")],
            attempt!["read", data],
            attempt!["read-by-number", secret.dev().to_string(), secret.ino().to_string()],
            attempt!["hard-link", p.at("outside/secret"), p.at("tree/new")],
            attempt!["hard-link", p.at("tree/file"), p.at("outside/new")],
            attempt!["clone", p.at("outside/secret"), p.at("tree/new")],
            attempt!["clone", p.at("tree/file"), p.at("outside/new")],
            attempt!["move", p.at("outside/secret"), p.at("tree/new")],
            attempt!["move", p.at("tree/file"), p.at("outside/new")],
            attempt!["swap", p.at("tree/file"), p.at("outside/secret")],
            attempt!["read", p.at("other/tree/file")],
            attempt!["write", p.at("other/tree/file")],
            attempt!["list", p.at("other")],
        ]
    });
}

#[test]
fn what_we_and_the_user_gave_for_reading_stays_unchanged() {
    refused(|p| {
        vec![
            attempt!["write", p.at("engine/bin/wine")],
            attempt!["create", p.at("engine/new")],
            attempt!["remove", p.at("engine/bin/wine")],
            attempt!["move", p.at("engine"), p.at("tree/engine")],
            attempt!["write", p.at("rules")],
            attempt!["remove", p.at("rules")],
            attempt!["move", p.at("tree/file"), p.at("rules")],
            attempt!["write", p.at("helper")],
            attempt!["move", p.at("tree/file"), p.at("helper")],
            attempt!["write", p.at("given/file")],
            attempt!["create", p.at("given/new")],
            attempt!["remove", p.at("given/file")],
            attempt!["read", p.at("Name.app/Contents/../../outside/secret")],
            attempt!["list", p.at("Name.app")],
            attempt!["create", p.at("Name.app/new")],
            // Through a second name it could be changed.
            attempt!["hard-link", p.at("engine/bin/wine"), p.at("tree/new")],
            attempt!["hard-link", p.at("given/file"), p.at("tree/new")],
        ]
    });
}

#[test]
fn our_files_stay_unchanged_inside_places_a_program_may_change() {
    let place = Place::new();
    for name in ["rules", "helper"] {
        fs::copy(place.at(name), place.at("tree").join(name)).unwrap();
    }
    let options = [
        ("--rules", place.at("tree/rules")),
        ("--helper", place.at("tree/helper")),
        ("--rw", place.at("engine/bin")),
    ];
    let attempts = ["tree/rules", "tree/helper", "engine/bin/wine"].map(|file| attempt!["write", place.at(file)]);
    assert_eq!(answers(place.probe_with(&options), &attempts), ["refused"; 3]);
    let mut open = place.probe_with(&options);
    open.arg("--open");
    assert_eq!(answers(open, &attempts), ["ok"; 3]);
}

/// Programs ask for the real path of a file, which macOS finds folder by folder.
#[test]
fn folders_above_are_seen_but_not_listed() {
    let place = Place::new();
    let mut options = Vec::new();
    let mut above = Vec::new();
    for option in ["--engine", "--tree", "--requests", "--ro", "--rw"] {
        let parent = place.at(option);
        fs::create_dir_all(parent.join("below")).unwrap();
        options.push((option, parent.join("below")));
        above.push(parent);
    }
    let look: Vec<_> = above.iter().map(|folder| attempt!["look", folder]).collect();
    let list: Vec<_> = above.iter().map(|folder| attempt!["list", folder]).collect();
    assert_eq!(answers(place.probe_with(&options), &look), ["ok"; 5]);
    assert_eq!(answers(place.probe_with(&options), &list), ["refused"; 5]);
}

#[test]
fn a_program_cannot_replace_its_folders() {
    refused(|p| {
        vec![
            attempt!["move", p.at("tree"), p.at("shared/tree")],
            attempt!["swap", p.at("tree"), p.at("shared/deep")],
            attempt!["remove", p.at("requests")],
            attempt!["move", p.at("requests"), p.at("tree/requests")],
            attempt!["swap", p.at("requests"), p.at("tree/sub")],
            attempt!["move", p.at("shared"), p.at("tree/shared")],
            attempt!["swap", p.at("shared"), p.at("tree/sub")],
            attempt!["remove", p.at("shared/deep/inner")],
            // The shared folder in it would follow a link put in the place of its parent.
            attempt!["move", p.at("shared/deep"), p.at("shared/moved")],
            attempt!["swap", p.at("shared/deep"), p.at("tree/sub")],
            attempt!["swap", p.at("given"), p.at("tree/sub")],
        ]
    });
}

#[test]
fn requests_are_plain_files_and_not_listed() {
    refused(|p| {
        fs::write(p.at("requests/waiting"), "text").unwrap();
        vec![
            attempt!["link", p.at("outside/secret"), p.at("requests/new")],
            attempt!["pipe", p.at("requests/new")],
            attempt!["folder", p.at("requests/new")],
            attempt!["listen", p.at("requests/new")],
            attempt!["list", p.at("requests")],
            attempt!["read", p.at("requests/waiting")],
        ]
    });
}

#[test]
fn no_file_becomes_a_program_with_other_rights() {
    refused(|p| vec![attempt!["setuid", p.at("tree/true")]]);
}

#[test]
fn macos_itself_is_there_for_reading() {
    let folders = [
        "/System",
        "/System/Volumes/Preboot/Cryptexes",
        "/usr",
        "/bin",
        "/sbin",
        "/private/etc",
        "/private/var/db/timezone",
        "/Library/Audio",
        "/Library/ColorSync",
        "/Library/Components",
        "/Library/CoreMediaIO",
        "/Library/Fonts",
        "/Library/GPUBundles",
        "/Library/Graphics",
        "/Library/Input Methods",
        "/Library/Keyboard Layouts",
        "/Library/Video",
    ];
    allowed(|_| {
        let mut attempts = folders.map(|f| attempt!["right-to-file", "file-read-data", f]).to_vec();
        attempts
            .extend(["/etc", "/tmp", "/var", "/private/tmp", "/Library", "/dev"].map(|place| attempt!["look", place]));
        attempts.extend(["/dev/null", "/dev/zero"].map(|device| attempt!["write", device]));
        attempts.extend(["/dev/random", "/dev/urandom"].map(|file| attempt!["right-to-file", "file-read-data", file]));
        attempts.push(attempt!["exists", "/var/run/resolv.conf"]);
        attempts.push(attempt!["read", "/var/run/resolv.conf"]);
        attempts
    });
    // macOS protects some of them from everybody, so there is nothing to compare with.
    refused_untested(&folders.map(|folder| attempt!["right-to-file", "file-write-create", folder]));
}

#[test]
fn the_shader_caches_are_the_only_ones() {
    let caches = Command::new("/usr/bin/getconf")
        .arg("DARWIN_USER_CACHE_DIR")
        .output()
        .unwrap();
    let caches = fs::canonicalize(String::from_utf8(caches.stdout).unwrap().trim()).unwrap();
    // The engine makes these folders too.
    let own = ["app.mach9", "app.mach9.loader"].map(|name| caches.join(name));
    own.iter().for_each(|cache| fs::create_dir_all(cache).unwrap());
    let ask = |rights: &[&str], folder: &Path| {
        let ask = |right: &&str| attempt!["right-to-file", right, folder];
        rights.iter().map(ask).collect::<Vec<_>>()
    };
    allowed(|_| {
        let mut attempts = vec![attempt!["look", &caches]];
        for cache in &own {
            attempts.extend(ask(&["file-read-data", "file-write-data", "file-write-create"], cache));
        }
        attempts
    });
    refused(|_| {
        let mut attempts = ask(&["file-read-data", "file-write-data"], &caches);
        for cache in &own {
            attempts.extend(ask(&["file-write-unlink"], cache));
        }
        attempts
    });
    // Other bottles would follow such a link.
    refused_untested(&own.map(|cache| attempt!["link", "/nowhere", cache.join("oc-sandbox-test")]));
}

#[test]
fn the_rest_of_the_mac_is_hidden_or_unchangeable() {
    let name = "/oc-sandbox-test";
    let places = [
        "/Applications",
        "/Library",
        "/Users/Shared",
        "/Volumes",
        "/opt",
        "/private/tmp",
        "/private/var/folders",
        "/private/var/log",
        "/private/var/tmp",
        "/usr/local",
        "/System/Volumes",
        "/System/Volumes/Data",
    ];
    let mut attempts: Vec<_> = places.iter().map(|place| attempt!["list", place]).collect();
    attempts.extend(["/Applications/Utilities", "/var/log", "/tmp/../Applications"].map(|p| attempt!["exists", p]));
    attempts.push(attempt!["list", "/Library/Keychains"]);
    attempts.extend(places.iter().map(|place| attempt!["create", format!("{place}{name}")]));
    attempts.extend(["/dev/tty", "/dev/ptmx", "/dev/disk0", "/dev/bpf0"].map(|device| attempt!["read", device]));
    refused_untested(&attempts);
}

#[test]
fn only_the_engine_and_the_helper_start() {
    refused(|p| vec![attempt!["start", "/usr/bin/true"], attempt!["start", p.at("tree/true")]]);
    allowed(|p| {
        fs::copy("/usr/bin/true", p.at("engine/bin/true")).unwrap();
        vec![attempt!["start", p.at("engine/bin/true")]]
    });
    // The helper keeps the sandbox, whatever it is told.
    let place = Place::new();
    let secret = place.at("outside/secret");
    let attempt = attempt!["exec", place.at("helper"), "--open", "--", "read", secret];
    assert_all(&place, &[attempt], "refused");
    assert_all(&place, &[attempt!["exec", place.at("tree/true")]], "refused");
}

/// macOS lets a process turn on another sandbox, but what the first one refuses stays refused.
#[test]
fn a_second_sandbox_opens_nothing() {
    let place = Place::new();
    let attempts = [
        attempt!["widen", place.at("outside")],
        attempt!["read", place.at("outside/secret")],
        attempt!["create", place.at("outside/new")],
        attempt!["read", place.at("tree/file")],
    ];
    assert_eq!(answers(place.probe(), &attempts), ["ok", "refused", "refused", "ok"]);
    // Alone, the wider one does open the folder.
    let mut open = place.probe();
    open.arg("--open");
    assert_eq!(answers(open, &attempts), ["ok"; 4]);
}

#[test]
fn only_programs_of_the_bottle_are_touched() {
    let waiting = |mut probe: Command| {
        let mut running = Running::new({
            probe.args(["--", "right", "process-fork", "wait", "60"]);
            probe
        });
        assert_eq!(running.line(), "right: ok");
        running
    };
    let attempts = |other: &Running| ["signal", "describe", "task-name"].map(|name| attempt![name, other.id()]);
    let place = Place::new();

    let mut open = place.probe();
    open.arg("--open");
    let free = waiting(open);
    let elsewhere = Place::new();
    let neighbour = waiting(elsewhere.probe());
    for other in [&free, &neighbour] {
        assert_all(&place, &attempts(other), "refused");
        assert_all(&place, &[attempt!["end", other.id()]], "refused");
        let mut open = place.probe();
        open.arg("--open");
        assert_eq!(answers(open, &attempts(other)), ["ok"; 3]);
    }

    allowed(|p| vec![attempt!["manage-child", p.at("helper")]]);
}

#[test]
fn the_network_is_open() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    allowed(|_| {
        vec![
            attempt!["tcp", server.local_addr().unwrap().to_string()],
            // This is where macOS answers which address a name has.
            attempt!["look", "/var/run/mDNSResponder"],
            attempt!["connect", "/var/run/mDNSResponder"],
        ]
    });
}

/// Tests take it away, but not from programs that talk to each other.
#[test]
fn the_internet_can_be_taken_away() {
    let place = Place::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let here = listener.local_addr().unwrap().to_string();
    let reach = |address: &str| {
        let mut probe = place.probe();
        probe.env("OPENCROSS_OFFLINE", "1");
        answers(probe, &[attempt!["tcp", address]])
    };
    assert_eq!(reach(&here), ["ok"]);
    // Kept for documentation, so nobody answers: it has to be refused at once.
    assert_eq!(reach("192.0.2.1:80"), ["refused"]);
}

#[test]
fn unix_sockets_only_of_the_bottle() {
    let place = Place::new();
    let _outside = UnixListener::bind(place.at("outside/s")).unwrap();
    let _shared = UnixListener::bind(place.at("shared/s")).unwrap();
    let _messages = UnixDatagram::bind(place.at("outside/m")).unwrap();
    let attempts = [
        attempt!["connect", place.at("outside/s")],
        attempt!["connect", place.at("shared/s")],
        attempt!["send", place.at("outside/m")],
    ];
    assert_all(&place, &attempts, "refused");
    let mut open = place.probe();
    open.arg("--open");
    assert_eq!(answers(open, &attempts), ["ok"; 3]);

    let _inside = UnixListener::bind(place.at("tree/s")).unwrap();
    let own = ServerFolder::of(&place.at("tree"));
    let _server = UnixListener::bind(own.0.join("s")).unwrap();
    assert_all(
        &place,
        &[
            attempt!["connect", place.at("tree/s")],
            attempt!["connect", own.0.join("s")],
            attempt!["listen", place.at("tree/own")],
        ],
        "ok",
    );
}

#[test]
fn the_server_of_another_bottle_is_out_of_reach() {
    let place = Place::new();
    let own = ServerFolder::of(&place.at("tree"));
    let other = ServerFolder::of(&place.at("other/tree"));
    assert_all(
        &place,
        &[
            attempt!["read", other.0.join("lock")],
            attempt!["write", other.0.join("lock")],
            attempt!["list", other.0.clone()],
            attempt!["list", other.0.parent().unwrap()],
            // A process outside opens the lock and must not be led elsewhere.
            attempt!["remove", own.0.clone()],
            attempt!["move", own.0.clone(), place.at("tree/server")],
            attempt!["link", other.0.join("lock"), own.0.join("new")],
        ],
        "refused",
    );
    assert_all(
        &place,
        &[
            attempt!["write", own.0.join("lock")],
            // The engine takes the way through the link `/tmp`.
            attempt!["enter", Path::new("/").join(own.0.strip_prefix("/private").unwrap())],
            attempt!["create", own.0.join("new")],
            attempt!["listen", own.0.join("socket")],
            attempt!["remove", own.0.join("socket")],
            // The first server after a restart of the Mac makes the folder of all of them.
            attempt!["look", own.0.parent().unwrap()],
            attempt!["right-to-file", "file-write-create", own.0.parent().unwrap()],
        ],
        "ok",
    );
}

#[test]
fn services_of_another_bottle_are_out_of_reach() {
    let place = Place::new();
    for name in [
        format!("wine-{}-msync", key(&place.at("other/tree"))),
        format!("/tmp/.wine-{}/server-{}", user(), key(&place.at("other/tree"))),
    ] {
        let mut server = place.probe();
        server.args(["--open", "--", "offer-service", &name, "wait", "60"]);
        let mut server = Running::new(server);
        assert_eq!(server.line(), "offer-service: ok");
        let mut open = place.probe();
        open.arg("--open");
        assert_eq!(answers(open, &[attempt!["find-service", &name]]), ["ok"]);
        assert_all(
            &place,
            &[attempt!["find-service", &name], attempt!["offer-service", &name]],
            "refused",
        );
    }
    assert_all(
        &place,
        &[
            attempt!["offer-service", format!("wine-{}-msync", key(&place.at("tree")))],
            attempt![
                "offer-service",
                format!("/tmp/.wine-{}/server-{}", user(), key(&place.at("tree")))
            ],
            attempt!["offer-service", format!("DXMT_shared_v2_{}", std::process::id())],
            attempt!["offer-service", format!("MULLION_shared_{}", std::process::id())],
        ],
        "ok",
    );
    refused(|_| {
        vec![attempt![
            "offer-service",
            format!("org.example.oc-{}", std::process::id())
        ]]
    });

    let own = format!("wine-{}-msync", key(&place.at("tree")));
    let mut server = place.probe();
    server.args(["--", "offer-service", &own, "wait", "60"]);
    let mut server = Running::new(server);
    assert_eq!(server.line(), "offer-service: ok");
    assert_all(&place, &[attempt!["find-service", &own]], "ok");
}

#[test]
fn services_that_hand_out_what_is_hidden() {
    let hidden = [
        "com.apple.secd",
        "com.apple.securityd.xpc",
        "com.apple.security.agent",
        "com.apple.authd",
        "com.apple.accountsd.accountmanager",
        "com.apple.metadata.mds",
        "com.apple.spotlight.IndexAgent",
        "com.apple.corespotlightservice",
        "com.apple.FSEvents",
        "com.apple.coreservices.sharedfilelistd.xpc",
        "com.apple.quicklook.ThumbnailsAgent",
        "com.apple.FileProvider",
        "com.apple.FileCoordination",
        "com.apple.bird",
        "com.apple.cloudd",
        "com.apple.lsd.modifydb",
        "com.apple.xpc.smd",
        "com.apple.backgroundtaskmanagement",
        "com.apple.shortcuts.daemon",
        "com.apple.DiskArbitration.diskarbitrationd",
        "com.apple.diskmanagementd",
        "org.example.another-program",
    ];
    refused(|_| hidden.map(|name| attempt!["right-to-service", name]).into());
    let needed = [
        "com.apple.audio.audiohald",
        "com.apple.cfprefsd.daemon",
        // The certificates that secure connections are checked with.
        "com.apple.SecurityServer",
        "com.apple.pasteboard.1",
        "com.apple.system.notification_center",
        "com.apple.tccd",
        "com.apple.windowserver.active",
    ];
    allowed(|_| needed.map(|name| attempt!["right-to-service", name]).into());
}

#[test]
fn rights_that_reach_outside() {
    refused(|_| {
        let mut attempts = [
            "lsopen",
            "appleevent-send",
            "job-creation",
            "authorization-right-obtain",
            "file-mount",
            "file-mount-update",
            "file-unmount",
            "managed-preference-read",
            "mach-priv-task-port",
            "nvram-get",
            "system-privilege",
        ]
        .map(|right| attempt!["right", right])
        .to_vec();
        attempts.extend([
            attempt!["right-to-settings", "com.apple.finder"],
            attempt!["right-to-settings", "org.example.another-program"],
            attempt!["right-to-change-settings", "com.apple.finder"],
            attempt!["right-to-change-settings", "com.apple.WindowManager"],
            attempt!["right-to-change-settings", "kCFPreferencesAnyApplication"],
        ]);
        attempts
    });
    allowed(|_| {
        [
            "kCFPreferencesAnyApplication",
            "app.mach9.loader",
            "com.apple.HIToolbox",
            // Whether Stage Manager is on.
            "com.apple.WindowManager",
        ]
        .map(|name| attempt!["right-to-settings", name])
        .into()
    });
    // To show the icon of a program in the Dock, or hand a file to another app.
    allowed(|p| {
        [p.at("engine/bin/wine"), p.at("tree/file"), p.at("shared/file")]
            .map(|file| attempt!["right-to-file", "file-issue-extension", file])
            .into()
    });
}

#[test]
fn shared_memory_of_other_programs() {
    let name = format!("oc-{}", std::process::id());
    let mut open = Place::new().probe();
    open.arg("--open");
    assert_eq!(answers(open, &[attempt!["create-memory", &name]]), ["ok"]);
    refused_untested(&[
        attempt!["open-memory", &name],
        attempt!["create-memory", format!("{name}-new")],
    ]);
    refused(|_| vec![attempt!["semaphore", &name], attempt!["right", "ipc-sysv-shm"]]);
    allowed(|_| {
        vec![
            attempt!["open-memory", "apple.shm.notification_center"],
            attempt!["open-memory", "com.apple.AppleDatabaseChanged"],
        ]
    });
    let mut open = Place::new().probe();
    open.arg("--open");
    assert_eq!(
        answers(
            open,
            &[attempt!["open-memory", &name], attempt!["remove-memory", &name]]
        ),
        ["ok", "ok"]
    );
}

#[test]
fn unusual_names() {
    let long = "l".repeat(200);
    for name in [
        "with space",
        "quo\"te's",
        "Übung é",
        "e\u{301}",
        "🎮 日本",
        "a)(b;c\\d*?[x]",
        "%s$HOME`x`",
        &long,
    ] {
        let place = Place::called(name);
        assert_all(
            &place,
            &[
                attempt!["read", place.at("tree/file")],
                attempt!["create", place.at("tree/new")],
                attempt!["read", place.at("given/file")],
                attempt!["create", place.at("shared/new")],
                attempt!["read", place.at("engine/bin/wine")],
                attempt!["create", place.at("requests/new")],
            ],
            "ok",
        );
        assert_all(
            &place,
            &[
                attempt!["read", place.at("outside/secret")],
                attempt!["create", place.at("given/new")],
                attempt!["move", place.at("shared"), place.at("tree/new")],
            ],
            "refused",
        );
    }
}

/// macOS ignores case in names; the profile does not.
#[test]
fn a_path_in_another_case_means_the_same_folder() {
    let place = Place::called("Mixed");
    let other = |name| place.root.with_file_name("mIXED").join(name);
    let probe = place.probe_with(&[
        ("--engine", other("engine")),
        ("--tree", other("tree")),
        ("--rules", other("rules")),
        ("--helper", other("helper")),
        ("--requests", other("requests")),
    ]);
    let attempts = [
        attempt!["read", place.at("tree/file")],
        attempt!["read", place.at("outside/secret")],
    ];
    assert_eq!(answers(probe, &attempts), ["ok", "refused"]);
}

#[test]
fn the_innermost_shared_folder_decides() {
    let place = Place::new();
    fs::create_dir_all(place.at("shared/deep/inner/most")).unwrap();
    fs::write(place.at("shared/deep/inner/most/file"), "text").unwrap();
    let mut probe = place.probe();
    probe
        .arg("--ro")
        .arg(place.at("shared/deep"))
        .arg("--rw")
        .arg(place.at("given"));
    let attempts = [
        attempt!["create", place.at("shared/new")],
        attempt!["read", place.at("shared/deep/inner/most/file")],
        attempt!["create", place.at("shared/deep/new")],
        attempt!["create", place.at("shared/deep/inner/most/new")],
        attempt!["create", place.at("given/new")],
    ];
    assert_eq!(answers(probe, &attempts), ["ok", "ok", "refused", "ok", "ok"]);
}

/// A disk that is not connected, or a folder that was moved, must not keep a program from starting.
#[test]
fn shared_folders_that_are_gone_are_left_out() {
    let place = Place::new();
    symlink(place.at("outside"), place.at("link")).unwrap();
    for gone in [
        "missing",
        "missing/below",
        "outside/secret/below",
        "link",
        "link/",
        "link/missing",
    ] {
        for option in ["--ro", "--rw"] {
            let probe = place.probe_with(&[(option, place.at(gone)), ("--rw", place.at("shared"))]);
            let attempts = [
                attempt!["create", place.at("shared/new")],
                attempt!["remove", place.at("shared/new")],
                attempt!["read", place.at("outside/secret")],
                attempt!["read", place.at("link/secret")],
            ];
            assert_eq!(
                answers(probe, &attempts),
                ["ok", "ok", "refused", "refused"],
                "{option} {gone}"
            );
        }
    }
}

/// macOS reads the names of programs there, and the Dock their icon.
#[test]
fn the_folder_with_the_names_is_only_for_reading() {
    let place = Place::new();
    let faces = place.at("faces");
    let loader = place.at("faces/one/Contents/MacOS/wine");
    let probe = || place.probe_with(&[("--faces", faces.clone()), ("--loader", loader.clone())]);
    let file = place.at("faces/one/name");
    // The engine's server is in the sandbox of whoever began the session, and opens files for programs that come later.
    let mut early = place.probe_with(&[("--faces", faces.clone())]);
    let attempts = [
        attempt!["look", place.at("tree/file")],
        attempt!["wait", "3"],
        attempt!["read", file.clone()],
    ];
    let mut early = early
        .arg("--")
        .args(attempts.iter().flatten())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = BufReader::new(early.stdout.take().unwrap()).lines();
    assert_eq!(said.next().unwrap().unwrap(), "look: ok");
    fs::create_dir_all(loader.parent().unwrap()).unwrap();
    fs::write(&file, "text").unwrap();
    assert_eq!(said.last().unwrap().unwrap(), "read: ok");
    early.wait().unwrap();

    let attempts = [
        attempt!["read", file.clone()],
        attempt!["right-to-file", "file-issue-extension", file.clone()],
        attempt!["create", place.at("faces/new")],
        attempt!["remove", file],
    ];
    assert_eq!(answers(probe(), &attempts), ["ok", "ok", "refused", "refused"]);

    // The engine starts programs from this one file, and from no other in there.
    let other = place.at("faces/one/Contents/MacOS/other");
    for program in [&loader, &other] {
        fs::copy("/usr/bin/true", program).unwrap();
    }
    let starts = [attempt!["start", loader.clone()], attempt!["start", other]];
    assert_eq!(answers(probe(), &starts), ["ok", "refused"]);
    let without = place.probe_with(&[("--faces", faces.clone())]);
    assert_eq!(answers(without, &starts), ["refused", "refused"]);

    // And no program can put its own code there.
    let attempts = [
        attempt!["write", loader.clone()],
        attempt!["remove", loader.clone()],
        attempt!["move", loader.clone(), place.at("tree/new")],
        attempt!["move", place.at("tree/true"), loader.clone()],
        attempt!["move", place.at("faces/one"), place.at("tree/one")],
    ];
    assert_eq!(answers(probe(), &attempts), ["refused"; 5]);
    fs::remove_file(&loader).unwrap();
    let attempts = [
        attempt!["create", loader.clone()],
        attempt!["clone", place.at("tree/true"), loader.clone()],
        attempt!["link", place.at("tree/true"), loader.clone()],
        attempt!["hard-link", place.at("tree/true"), loader.clone()],
    ];
    assert_eq!(answers(probe(), &attempts), ["refused"; 4]);
    let around = [("--rw", faces.clone()), ("--faces", faces.clone())];
    let output = place.probe_with(&around).args(["--", "read"]).output().unwrap();
    assert_eq!(output.status.code(), Some(72), "a shared folder may not hold it");
}

/// Nothing may run when anything about the specification is doubtful.
#[test]
fn doubtful_specifications_are_errors() {
    let place = Place::new();
    symlink(place.at("outside"), place.at("link")).unwrap();
    let with = |changes: &[(&str, PathBuf)]| {
        let mut probe = place.probe_with(changes);
        let output = probe.args(["--", "read"]).arg(place.at("tree/file")).output().unwrap();
        (output.status.code(), String::from_utf8(output.stdout).unwrap())
    };
    assert_eq!(with(&[]), (Some(0), "read: ok\n".into()));

    let wrong = [
        ("--engine", place.at("missing")),
        ("--tree", place.at("missing")),
        ("--rules", place.at("missing")),
        ("--helper", place.at("missing")),
        ("--requests", place.at("missing")),
        ("--launcher", place.at("missing")),
        ("--tree", place.at("link")),
        ("--tree", place.at("link/")),
        ("--tree", place.at("link/.")),
        ("--requests", place.at("link")),
        ("--engine", place.at("link")),
        ("--tree", "tree".into()),
        ("--rw", "".into()),
        ("--tree", place.at("engine/bin")),
        ("--rw", place.root.clone()),
        ("--ro", place.root.clone()),
        ("--ro", "/".into()),
        ("--rw", place.at("tree")),
        ("--rw", place.at("requests")),
        ("--rw", place.at("engine")),
    ];
    let wrong = wrong.map(|option| vec![option]).into_iter().chain([
        vec![("--rules", place.at("outside/secret")), ("--rw", place.at("outside"))],
        vec![("--helper", place.at("outside/secret")), ("--rw", place.at("outside"))],
    ]);
    for options in wrong {
        let (code, output) = with(&options);
        assert_eq!(code, Some(72), "{options:?}: {output}");
        assert!(
            output.starts_with("not started: SandboxFailed"),
            "{options:?}: {output}"
        );
    }
}

/// How a process outside tells which bottle a process belongs to.
#[test]
fn the_bottle_of_a_process_can_be_told_from_outside() {
    let place = Place::new();
    let mut inside = place.probe();
    inside
        .arg("--")
        .arg("read")
        .arg(place.at("tree/file"))
        .args(["wait", "60"]);
    let mut inside = Running::new(inside);
    assert_eq!(inside.line(), "read: ok");
    let pid = inside.child.id() as i32;
    let may_read = |path: &Path| oc_sandbox::may_read(pid, path);
    assert!(may_read(&place.at("tree")));
    assert!(may_read(&place.at("shared/file")));
    assert!(!may_read(&place.at("other/tree")));
    assert!(!may_read(&place.at("outside/secret")));
    assert!(!may_read(&place.at("missing")));
    assert!(
        !may_read(Path::new("/private/tmp")),
        "this tells a bottle from a process without a sandbox"
    );

    let free = sleeper();
    assert!(oc_sandbox::may_read(free.child.id() as i32, Path::new("/private/tmp")));
    drop(inside);
    assert!(!oc_sandbox::may_read(pid, &place.at("tree")), "ended");
}
