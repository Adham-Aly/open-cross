//! What belongs to the person survives updates, undo and programs that make shortcuts of their own.

use super::*;
use crate::portable;
use oc_testkit::{Operation, behaviour::Write};

/// An installer whose shortcuts start this program with these arguments.
fn sets_up(program: &str, links: &[(&str, &str)]) -> Behaviour {
    let link = |(name, args): &(&str, &str)| oc_testkit::behaviour::Shortcut {
        args: (*args).into(),
        // As a real shortcut, which knows the time of its target, it differs every time.
        description: format!("{:?}", std::time::Instant::now()),
        ..shortcut(DESKTOP, name, program)
    };
    Behaviour {
        writes: vec![Write::from(program)],
        shortcut: links.iter().map(link).collect(),
        ..Behaviour::default()
    }
}

/// What the library shows: name, target, arguments, shown.
fn programs(b: &BottleFile) -> Vec<(&str, &str, String, bool)> {
    let all = b.programs.iter();
    all.map(|p| (p.name.as_str(), target(p), p.args.join(" "), p.shown))
        .collect()
}

#[test]
fn an_update_does_not_touch_what_the_person_has_set() {
    let bench = Bench::new();
    let exe = r"C:\Program Files\App\App.exe";
    let first = bench.install_app(&sets_up(exe, &[("App 1.0", ""), ("App Safe Mode", "--safe")]), None);
    let first = first.unwrap();
    let set = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        bench
            .store
            .update(first.bottle, &mut |b| {
                b.programs[0].args.clone_from(&args);
                Ok(())
            })
            .unwrap();
    };
    set(&["-windowed"]);
    let update = |program: &str, version: &str| {
        let links = [(version, "--new"), ("App Safe Mode", "--safe")];
        bench
            .install_app(&sets_up(program, &links), Some(first.bottle))
            .unwrap();
        bench.only_bottle()
    };
    // The same file: no second tile, the new name, the person's arguments.
    let b = update(exe, "App 2.0");
    let safe = ("App Safe Mode", exe, "--safe".to_owned(), false);
    assert_eq!(programs(&b), [("App 2.0", exe, "-windowed".into(), true), safe]);

    // In another place, with arguments that are the installer's again.
    set(&["--new"]);
    fs::remove_dir_all(bench.tree(&b).join("drive_c/Program Files/App")).unwrap();
    let moved = r"C:\Program Files\App 3\App.exe";
    let links = [("App 3.0", "--newer"), ("App Safe Mode", "--safe")];
    bench.install_app(&sets_up(moved, &links), Some(first.bottle)).unwrap();
    let b = bench.only_bottle();
    let safe = ("App Safe Mode", moved, "--safe".to_owned(), false);
    assert_eq!(programs(&b), [("App 3.0", moved, "--newer".into(), true), safe]);
    let ids: Vec<_> = b.programs.iter().map(|p| p.id).collect();
    assert_eq!(ids, first.programs);

    // And with the person's own name and arguments.
    let mine = |b: &mut BottleFile| {
        b.programs[0].name = "Mine".into();
        b.programs[0].args = vec!["-x".into()];
        Ok(())
    };
    bench.store.update(first.bottle, &mut |b| mine(b)).unwrap();
    fs::remove_dir_all(bench.tree(&b).join("drive_c/Program Files/App 3")).unwrap();
    let b = update(r"C:\Program Files\App 4\App.exe", "App 4.0");
    let shown = ("Mine", r"C:\Program Files\App 4\App.exe", "-x".to_owned(), true);
    assert_eq!(programs(&b)[0], shown);
    bench.assert_sound();
}

#[test]
fn undo_brings_the_earlier_name_back() {
    let bench = Bench::new();
    let exe = r"C:\Program Files\App\App.exe";
    let id = bench
        .install_app(&sets_up(exe, &[("App 1.0", "")]), None)
        .unwrap()
        .bottle;
    bench.install_app(&sets_up(exe, &[("App 2.0", "")]), Some(id)).unwrap();
    assert_eq!(bench.only_bottle().programs[0].name, "App 2.0");
    bench.undo(id).unwrap();
    assert_eq!(bench.only_bottle().programs[0].name, "App 1.0");
    let launcher = fs::read_to_string(launcher(bench.layout(), bench.only_bottle().programs[0].id)).unwrap();
    assert!(launcher.contains("App 1.0"), "{launcher}");
    bench.assert_sound();
}

#[test]
fn an_update_without_shortcuts_that_moves_the_program() {
    // Its entry has the same key as before, and nothing else tells where the program went.
    let bench = Bench::new();
    let version = |number: &str| {
        let folder = format!(r"C:\Program Files\App\{number}");
        Behaviour {
            writes: vec![Write::from(format!(r"{folder}\App.exe").as_str())],
            uninstall: vec![oc_testkit::behaviour::Uninstall {
                key: "App".into(),
                name: format!("App {number}"),
                version: number.into(),
                location: folder,
                ..Default::default()
            }],
            ..Behaviour::default()
        }
    };
    let first = bench.install_app(&version("1.0"), None).unwrap();
    fs::remove_dir_all(bench.tree(&bench.only_bottle()).join("drive_c/Program Files/App/1.0")).unwrap();
    let second = bench.install_app(&version("2.0"), Some(first.bottle)).unwrap();
    assert_eq!(second.programs, first.programs);
    assert_eq!(
        target(&bench.only_bottle().programs[0]),
        r"C:\Program Files\App\2.0\App.exe"
    );
    bench.assert_sound();
}

#[test]
fn a_newer_portable_program_takes_the_place_of_the_old_one() {
    let bench = Bench::new();
    let downloads = bench.layout().home.join("Downloads");
    // Unpacked archives often hold one folder with the version in its name.
    let version = |number: &str| {
        let folder = downloads.join(number).join("Tool");
        write_program(
            &folder.join(format!("tool-{number}/tool-{number}.exe")),
            &Behaviour::default(),
        );
        fs::write(folder.join(format!("tool-{number}/{number}.txt")), "").unwrap();
        let mut i = oc_testkit::inspection(&folder, FileKind::Folder);
        i.title = "Tool".into();
        i
    };
    let first = bench.install(&file_request(version("1.2"), None)).unwrap();
    let b = bench.only_bottle();
    assert_eq!(target(&b.programs[0]), r"C:\Programs\Tool\tool-1.2.exe");
    let settings = bench.tree(&b).join("drive_c/Programs/Tool/tool.ini");
    fs::write(&settings, "mine").unwrap();
    let mine = |b: &mut BottleFile| {
        b.programs[0].name = "Mine".into();
        Ok(())
    };
    bench.store.update(b.id, &mut |b| mine(b)).unwrap();

    let second = bench.install(&file_request(version("1.3"), Some(b.id))).unwrap();
    assert_eq!(second.programs, first.programs);
    let b = bench.only_bottle();
    assert_eq!(
        programs(&b),
        [("Mine", r"C:\Programs\Tool\tool-1.3.exe", String::new(), true)]
    );
    let settings = bench.tree(&b).join("drive_c/Programs/Tool/tool.ini");
    assert_eq!(fs::read_to_string(settings).unwrap(), "mine");
    bench.assert_sound();

    bench.undo(b.id).unwrap();
    let b = bench.only_bottle();
    assert_eq!(
        programs(&b),
        [("Mine", r"C:\Programs\Tool\tool-1.2.exe", String::new(), true)]
    );
    assert_eq!(b.programs[0].id, first.programs[0]);
    bench.assert_sound();
}

#[test]
fn another_portable_program_in_the_same_bottle_is_a_new_one() {
    let bench = Bench::new();
    let downloads = bench.layout().home.join("Downloads");
    let request = |name: &str, bottle| {
        let file = downloads.join(format!("{name}.exe"));
        write_program(&file, &Behaviour::default());
        let mut i = oc_testkit::inspection(&file, FileKind::Program(oc_testkit::pe_info()));
        i.title = name.into();
        file_request(i, bottle)
    };
    let first = bench.install(&request("One", None)).unwrap();
    let second = bench.install(&request("Two", Some(first.bottle))).unwrap();
    assert_ne!(first.programs, second.programs);
    let b = bench.only_bottle();
    assert_eq!(b.programs.iter().filter(|p| p.shown).count(), 2);
    bench.assert_sound();
}

#[test]
fn a_program_that_makes_a_shortcut_to_itself_was_no_installer() {
    let bench = Bench::new();
    let file = bench.layout().home.join("Downloads/browser.exe");
    write_program(&file, &Behaviour::default());
    let mut i = oc_testkit::inspection(&file, FileKind::Program(oc_testkit::pe_info()));
    i.title = "Browser".into();
    let opened = bench.install(&file_request(i, None)).unwrap();
    let b = bench.only_bottle();
    let link = oc_testkit::behaviour::Shortcut {
        args: "--profile work".into(),
        ..shortcut(DESKTOP, "Work", target(&b.programs[0]))
    };
    fs::write(
        bench.tree(&b).join("drive_c/users/Public/Desktop/Work.lnk"),
        oc_testkit::lnk::build(&link),
    )
    .unwrap();
    assert_eq!(portable::adopt(&bench.context(), opened.bottle).unwrap(), []);
    assert_eq!(bench.only_bottle(), b);
}

#[test]
fn a_receipt_tells_of_the_last_install() {
    // After an undo without a session in between, the next tree has the number of the one that was undone.
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let update = Behaviour {
        shortcut: vec![shortcut(START_MENU, "App", r"C:\Program Files\App\App.exe")],
        ..app()
    };
    for name in ["App 2.exe", "App 3.exe"] {
        let file = oc_testkit::installer(&bench.download(name, &update), InstallerFamily::Nsis);
        let installed = bench.install(&file_request(file, Some(id))).unwrap();
        let receipt = bench.store.receipt(id, installed.programs[0]).unwrap().unwrap();
        assert_eq!((receipt.tree, &*receipt.source_name), (2, name));
        bench.undo(id).unwrap();
    }
}

#[test]
fn an_installer_that_cannot_be_started_did_not_succeed() {
    // Its error 2 is Inno's code for a person who pressed Cancel.
    let bench = Bench::new();
    let b = bench.install_app(&app(), None).map(|_| bench.only_bottle()).unwrap();
    let command = crate::runner::Command {
        bottle: &b,
        tree: b.live_tree,
        line: r#""C:\none.exe""#.into(),
        folder: r"C:\".into(),
        silent: false,
        as_x64: false,
    };
    let mut log = crate::joblog::JobLog::open(bench.layout(), JobId::new());
    let e = crate::runner::run(&bench.context(), &command, &mut log).unwrap_err();
    assert_eq!((e.code, e.params["exit"].as_str()), (Code::InstallerFailed, "2"));
}

/// An engine whose server has to be killed when it stops a tree that is to be kept, so that what was written to the registry
/// may be lost.
struct Unsaved<'a> {
    engine: &'a MockEngine,
    /// Only after this program.
    after: Option<&'a str>,
}
impl Engine for Unsaved<'_> {
    fn id(&self) -> &EngineId {
        self.engine.id()
    }
    fn check(&self) -> Result<()> {
        self.engine.check()
    }
    fn create_template(&self, dest: &Path, progress: &dyn Progress) -> Result<()> {
        self.engine.create_template(dest, progress)
    }
    fn rules_text(&self, bottle: &BottleFile) -> Result<String> {
        self.engine.rules_text(bottle)
    }
    fn plan_program(&self, request: &LaunchRequest<'_>) -> Result<LaunchPlan> {
        self.engine.plan_program(request)
    }
    fn plan_command(&self, b: &BottleFile, tree: u32, command: &[String], read_only: &[PathBuf]) -> Result<LaunchPlan> {
        self.engine.plan_command(b, tree, command, read_only)
    }
    fn run_until(&self, plan: &LaunchPlan, limit: Option<Duration>, cancel: &CancelToken) -> Result<RunOutput> {
        self.engine.run_until(plan, limit, cancel)
    }
    fn apply_settings(&self, bottle: &BottleFile, tree: u32) -> Result<()> {
        self.engine.apply_settings(bottle, tree)
    }
    fn session(&self, tree: &Path) -> Result<Option<Session>> {
        self.engine.session(tree)
    }
    fn stop_and_confirm(&self, tree: &Path, limit: Duration) -> Result<()> {
        self.engine.stop_and_confirm(tree, limit)
    }
    fn stop_and_save(&self, tree: &Path, limit: Duration) -> Result<bool> {
        let runs = self.engine.calls().into_iter().rfind(|c| c.operation == Operation::Run);
        let program = runs.and_then(|c| c.command.into_iter().next());
        let is_killed = match self.after {
            Some(after) => program.as_deref() == Some(after) && self.session(tree)?.is_some(),
            None => true,
        };
        self.stop_and_confirm(tree, limit).map(|()| !is_killed)
    }
}

/// The server had to be killed, but by then it had written everything. That is no reason to install all of it again.
#[test]
fn what_is_in_the_registry_counts_however_the_engine_ended() {
    let bench = Bench::new();
    let services = Services {
        engine: &Unsaved {
            engine: &bench.engine,
            after: Some(r"C:\opencross\oc-runner.exe"),
        },
        ..bench.services()
    };
    let cx = Context::new(&services, &bench.sink, &bench.cancel, &bench.host);
    transaction::install(&cx, &bench.request(&app(), None)).unwrap();
    bench.assert_sound();
    assert_eq!(installer_runs(&bench), 1);
}

/// How often the installer was started.
fn installer_runs(bench: &Bench) -> usize {
    bench.logs().matches("App.exe\" /S").count() + bench.logs().matches("App.exe /S").count()
}

#[test]
fn an_install_whose_registry_was_lost_is_done_once_more() {
    let bench = Bench::new();
    bench.engine.kill_next_server();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    bench.assert_sound();
    assert_eq!(installer_runs(&bench), 2);
    let b = bench.only_bottle();
    assert_eq!((b.id, b.live_tree, b.previous_tree), (id, 1, None));
    let states = std::mem::take(&mut *bench.sink.states.lock().unwrap());
    use JobState::*;
    assert_eq!(
        states,
        [
            Planned, Copying, Installing, Copying, Installing, Installed, Committed, Finished
        ]
    );

    // An update as well, and what is there stays until the end.
    bench.engine.kill_next_server();
    bench.install_app(&app(), Some(id)).unwrap();
    bench.assert_sound();
    let b = bench.only_bottle();
    assert_eq!((b.live_tree, b.previous_tree), (2, Some(1)));
}

#[test]
fn a_tree_that_may_lack_parts_of_its_registry_is_not_committed() {
    let bench = Bench::new();
    bench.engine.kill_next_servers(2);
    let e = bench.install_app(&app(), None).unwrap_err();
    assert_eq!((e.code, e.params["name"].as_str()), (Code::InstallNotSaved, "App"));
    assert_eq!(installer_runs(&bench), 2);
    assert_eq!(bench.store.ids().unwrap(), []);
    bench.assert_sound();

    let id = bench.install_app(&app(), None).unwrap().bottle;
    let before = snapshot(&bench.layout().bottle(id));
    bench.engine.kill_next_servers(2);
    assert_eq!(
        bench.install_app(&app(), Some(id)).unwrap_err().code,
        Code::InstallNotSaved
    );
    assert_eq!(snapshot(&bench.layout().bottle(id)), before);
    bench.assert_sound();
}

/// The person has answered its questions, and only they can do that again.
#[test]
fn an_installer_with_windows_is_not_run_again_without_a_word() {
    let bench = Bench::new();
    bench.engine.kill_next_server();
    let request = Request {
        visible: true,
        ..bench.request(&app(), None)
    };
    assert_eq!(bench.install(&request).unwrap_err().code, Code::InstallNotSaved);
    assert_eq!(bench.store.ids().unwrap(), []);
    bench.assert_sound();
}

#[test]
fn a_restart_that_may_lack_parts_of_its_registry_is_not_committed() {
    let bench = Bench::new();
    let services = Services {
        engine: &Unsaved {
            engine: &bench.engine,
            after: Some("wineboot"),
        },
        ..bench.services()
    };
    let cx = Context::new(&services, &bench.sink, &bench.cancel, &bench.host);
    let install = |exit| transaction::install(&cx, &bench.request(&Behaviour { exit, ..app() }, None));
    assert_eq!(install(3010).unwrap_err().code, Code::InstallNotSaved);
    assert_eq!(bench.store.ids().unwrap(), []);
    install(0).unwrap();
    bench.assert_sound();
}

/// The smallest icon file: one picture in one colour.
fn icon(red: u8) -> Vec<u8> {
    const SIDE: u32 = 16;
    let mut out = Vec::new();
    let mut put = |bytes: &[u8]| out.extend_from_slice(bytes);
    let picture = 40 + SIDE * SIDE * 4 + SIDE * 4;
    put(&[0, 0, 1, 0, 1, 0, SIDE as u8, SIDE as u8, 0, 0, 1, 0, 32, 0]);
    put(&[picture, 22, 40, SIDE, SIDE * 2, 1 | 32 << 16]
        .map(u32::to_le_bytes)
        .concat());
    put(&[0; 24]);
    put(&[0x20, 0x40, red, 0xff].repeat((SIDE * SIDE) as usize));
    put(&vec![0; (SIDE * 4) as usize]);
    out
}

#[test]
fn installing_the_same_again_refreshes_the_icon_and_the_receipt() {
    let bench = Bench::new();
    let mut setup = app();
    setup.shortcut[0].icon = r"C:\Program Files\App\App.ico".into();
    let without_shortcut = Behaviour {
        shortcut: Vec::new(),
        ..app()
    };
    for setup in [setup, without_shortcut] {
        let install = |name: &str, bottle| {
            let file = oc_testkit::installer(&bench.download(name, &setup), InstallerFamily::Nsis);
            let title = "App".into();
            bench
                .install(&file_request(Inspection { title, ..file }, bottle))
                .unwrap()
        };
        let first = install("App.exe", None);
        let b = bench.store.load(first.bottle).unwrap();
        let picture = bench.layout().icons(b.id).join(format!("{}.png", first.programs[0]));
        assert!(!picture.exists());
        // This time it brings a better picture.
        fs::write(bench.tree(&b).join("drive_c/Program Files/App/App.ico"), icon(0x80)).unwrap();
        let again = install("App again.exe", Some(b.id));

        assert_eq!(again, first);
        assert_eq!(bench.store.load(b.id).unwrap().programs, b.programs);
        let receipt = bench.store.receipt(b.id, again.programs[0]).unwrap().unwrap();
        assert_eq!((receipt.tree, &*receipt.source_name), (2, "App again.exe"));
        assert!(!receipt.uninstall_command.is_empty());
        // Named by the shortcut, or just lying beside the program.
        assert!(picture.exists());
    }
    bench.assert_sound();
}

#[test]
fn undo_brings_the_earlier_icon_and_receipt_back() {
    let bench = Bench::new();
    let mut setup = app();
    setup.shortcut[0].icon = r"C:\Program Files\App\App.ico".into();
    let install = |name: &str, bottle| {
        let file = oc_testkit::installer(&bench.download(name, &setup), InstallerFamily::Nsis);
        let title = "App".into();
        bench
            .install(&file_request(Inspection { title, ..file }, bottle))
            .unwrap()
    };
    let first = install("App 1.exe", None);
    let (id, program) = (first.bottle, first.programs[0]);
    let ico = |tree| bench.layout().tree(id, tree).join("drive_c/Program Files/App/App.ico");
    let picture = bench.layout().icons(id).join(format!("{program}.png"));
    let source = || {
        bench
            .store
            .receipt(id, program)
            .unwrap()
            .map(|r| (r.tree, r.source_name))
    };

    fs::write(ico(1), icon(0x20)).unwrap();
    install("App 2.exe", Some(id));
    let earlier = fs::read(&picture).unwrap();
    for is_gone in [false, true] {
        fs::write(ico(2), icon(0xf0)).unwrap();
        install("App 3.exe", Some(id));
        assert_ne!(fs::read(&picture).unwrap(), earlier);
        assert_eq!(source(), Some((3, "App 3.exe".into())));
        fs::write(ico(2), icon(0x20)).unwrap();
        if is_gone {
            fs::remove_file(ico(2)).unwrap();
        }
        let launcher = launcher(bench.layout(), program);
        fs::write(&launcher, "that of the newer one").unwrap();

        bench.undo(id).unwrap();
        // The program itself has none.
        assert_eq!(fs::read(&picture).ok(), (!is_gone).then(|| earlier.clone()));
        assert_eq!(source(), Some((2, "App 2.exe".into())));
        assert!(fs::read_to_string(&launcher).unwrap().ends_with("App true"));
        bench.assert_sound();
    }
}

#[test]
fn a_new_entry_does_not_replace_what_the_shortcut_says() {
    // The update leaves the shortcut as it is, and has a new product code.
    let bench = Bench::new();
    let mut setup = app();
    setup.shortcut[0].work_dir = r"C:\Data".into();
    let id = bench.install_app(&setup, None).unwrap().bottle;
    let old = bench.only_bottle();
    assert_eq!(old.programs[0].work_dir, r"C:\Data");
    setup.shortcut.clear();
    setup.uninstall[0].key = "App 2".into();
    let updated = bench.install_app(&setup, Some(id)).unwrap();
    assert_eq!(updated.programs, [old.programs[0].id]);
    assert_eq!(bench.only_bottle().programs, old.programs);
    bench.assert_sound();
}

#[test]
fn undo_leaves_something_to_open() {
    let bench = Bench::new();
    let id = bench.install_app(&app(), None).unwrap().bottle;
    let more = Behaviour::installs("More", Behaviour::default());
    bench.install_app(&more, Some(id)).unwrap();
    // The person hides the first program, because there is the second.
    let hide = |b: &mut BottleFile| {
        b.programs[0].shown = false;
        assert!(b.programs[1].shown);
        Ok(())
    };
    let b = bench.store.update(id, &mut { hide }).unwrap();
    bench.host.build_launcher(bench.layout(), &b, &b.programs[0]).unwrap();
    bench.undo(id).unwrap();
    bench.assert_sound();
    let only = &bench.only_bottle().programs[0];
    let launcher = fs::read_to_string(launcher(bench.layout(), only.id)).unwrap();
    assert!(launcher.ends_with("App true"), "{launcher}");
}
