//! A game whose Steam is not open: its helper opens Steam's own Mac app, which starts the game. Here macOS really opens it,
//! behind the app in front, and the fake Steam shows no window.

use super::*;

const SECONDS: Duration = Duration::from_secs(5);

struct Steam {
    b: Bottle,
    game: ProgramId,
}

impl Steam {
    fn new() -> Self {
        let b = bottle(Behaviour::hangs());
        let l = b.layout().clone();
        fs::copy(oc_testkit::built_program("opencross-launcher").unwrap(), l.stub()).unwrap();
        let game = ProgramEntry {
            target: Target::SteamGame { app_id: 70 },
            class: ProgramClass::Game,
            ..oc_testkit::program("Half", "")
        };
        let client = r"C:\Program Files\Fixture\steam.exe";
        write_program(&b.fixture().with_file_name("steam.exe"), &Behaviour::hangs());
        let to_steam = &mut |bottle: &mut BottleFile| {
            bottle.kind = BottleKind::Steam;
            bottle.programs[0].target = Target::Windows { path: client.into() };
            bottle.programs.push(game.clone());
            Ok(())
        };
        b.store.update(b.id, to_steam).unwrap();
        fs::create_dir_all(&l.steam).unwrap();
        let bottle = b.store.load(b.id).unwrap();
        fs::write(l.rules(b.id), b.engine.rules_text(&bottle).unwrap()).unwrap();
        oc_launchers::build(&l, &bottle, &bottle.programs[0]).unwrap();
        Self { b, game: game.id }
    }

    /// Like the app: the moment of the click goes along.
    fn open(&self) -> Child {
        let mut command = Command::new(self.b.layout().helper());
        let (bottle, game, asked) = (self.b.id.to_string(), self.game.to_string(), micros_now().to_string());
        command.args([
            "launch",
            "--bottle",
            &bottle,
            "--program",
            &game,
            "--asked",
            &asked,
            "--behind",
        ]);
        command.env_clear().stdin(Stdio::null()).spawn().unwrap()
    }

    /// Like the app. When this returns, nothing runs, and nothing that was asked for before comes up later.
    #[track_caller]
    fn stop(&self) {
        let b = &self.b;
        fs::write(b.layout().stopping(b.id), "").unwrap();
        b.engine.stop_and_confirm(&b.tree(), Duration::from_secs(10)).unwrap();
        drop(b.store.lock_exclusive(b.id, SECONDS).unwrap());
        assert!(b.programs().is_empty());
    }

    /// `open` returns when Steam's process is there, so once both helpers are gone nothing can come any more.
    #[track_caller]
    fn stays_away(&self, mut game: Child) {
        assert!(wait_for_end(&mut game).success());
        self.b.wait_for_nobody();
        let left: Vec<_> = self.b.sessions();
        assert!(left.iter().all(|s| s.outcome == Outcome::Stopped), "{left:?}");
        assert!(self.b.problems().is_empty(), "{:?}", self.b.problems());
    }

    #[track_caller]
    fn works(&self) {
        let count = self.b.sessions().len();
        assert!(wait_for_end(&mut self.open()).success());
        self.b.wait_for_program();
        let sessions = self.b.sessions();
        assert_eq!((sessions.len(), sessions[0].program), (count + 1, Some(self.b.program)));
        assert!(self.b.log(&sessions[0]).contains(r#""-applaunch", "70""#));
    }
}

impl Drop for Steam {
    fn drop(&mut self) {
        // Makes macOS forget it.
        let _ = oc_launchers::remove(self.b.layout(), self.b.program);
    }
}

#[test]
fn a_game_opens_steam_which_can_be_stopped_and_opened_again() {
    let s = Steam::new();
    s.works();
    s.stop();
    s.b.wait_for_nobody();
    s.works();
    s.stop();
}

/// The helper of the game waits for its turn.
#[test]
fn stopped_before_steam_is_asked_for() {
    let s = Steam::new();
    let turn = fs::File::open(s.b.layout().sessions(s.b.id)).unwrap();
    turn.lock().unwrap();
    let game = s.open();
    std::thread::sleep(Duration::from_millis(300));
    s.stop();
    drop(turn);
    s.stays_away(game);
    assert!(s.b.sessions().is_empty());
    s.works();
    s.stop();
}

/// The helper of the game is done, and that of Steam waits for the bottle.
#[test]
fn stopped_while_steam_begins() {
    let s = Steam::new();
    let busy = s.b.store.lock_exclusive(s.b.id, Duration::ZERO).unwrap();
    let mut game = s.open();
    assert!(wait_for_end(&mut game).success());
    fs::write(s.b.layout().stopping(s.b.id), "").unwrap();
    drop(busy);
    s.stop();
    s.stays_away(game);
    assert!(s.b.sessions().is_empty());
    s.works();
    s.stop();
}

/// Whatever happens to be going on at that moment. Often macOS has been asked for Steam and has not started it yet.
#[test]
fn stopped_at_any_moment() {
    let s = Steam::new();
    for wait in (0..400).step_by(25) {
        let game = s.open();
        std::thread::sleep(Duration::from_millis(wait));
        s.stop();
        s.stays_away(game);
    }
    s.works();
    s.stop();
}
