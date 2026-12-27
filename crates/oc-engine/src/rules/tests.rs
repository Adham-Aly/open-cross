use super::*;
use crate::tests::{bottle, program};
use compatdb_core::VersionInfo;

const EVERYBODY: &str = "exe=*;dll_overrides=mshtml=default;env=allow_glsl_extension_directive_midshader=true";

/// The programs whose files show that they need something.
#[derive(Default)]
struct Shown {
    exact: &'static str,
    rgss3: Option<Target>,
    microsofts: bool,
    afp: bool,
}
impl Evidence for Shown {
    fn has_afp(&self) -> bool {
        self.afp
    }
    fn needs_exact(&self, path: &str) -> bool {
        path == self.exact
    }
    fn uses_rgss3(&self, target: &Target) -> bool {
        self.rgss3.as_ref() == Some(target)
    }
    fn wants_microsofts_runtime(&self) -> bool {
        self.microsofts
    }
}

/// It knows every rule.
fn newest() -> &'static Release {
    &crate::releases()[0]
}

/// Programs whose files show nothing special.
fn text(b: &BottleFile) -> Result<String> {
    super::text(b, newest(), &Shown::default())
}

/// The line of a program's own that a change adds, beside another program.
fn line(change: impl FnOnce(&mut ProgramEntry)) -> String {
    let mut p = program(r"C:\Games\Old Game.exe");
    change(&mut p);
    let text = text(&bottle(vec![p, program(r"C:\other.exe")])).unwrap();
    text.strip_prefix(EVERYBODY)
        .unwrap()
        .trim_start_matches('\n')
        .to_owned()
}
fn seen(b: &BottleFile, exe: &str) -> compatdb_core::Resolution {
    let table = Table::parse_strict(&text(b).unwrap()).unwrap();
    table.preview(exe, &VersionInfo::default())
}

#[test]
fn every_setting() {
    let game = "exe=Old Game.exe;";
    assert_eq!(line(|_| ()), "");
    assert_eq!(
        line(|p| p.settings.graphics = Graphics::Compatible),
        format!("{game}dxgi=wined3d;d3d9=wined3d;d3d8=wined3d;dll_overrides=d3d12core,nvapi64,nvngx=")
    );
    assert_eq!(
        line(|p| p.settings.graphics = Graphics::Alternative),
        format!("{game}dxgi=mullion")
    );
    assert_eq!(
        line(|p| p.settings.hide_direct3d12 = true),
        format!("{game}dll_overrides=d3d12core=")
    );
    let both = |p: &mut ProgramEntry| {
        p.settings.graphics = Graphics::Alternative;
        p.settings.hide_direct3d12 = true;
    };
    assert_eq!(line(both), format!("{game}dxgi=mullion;dll_overrides=d3d12,d3d12core="));
    assert_eq!(line(|p| p.settings.apple_opengl = true), format!("{game}opengl=cgl"));
    assert_eq!(
        line(|p| p.settings.old_program_mode = true),
        format!("{game}force_nx=false")
    );
    assert_eq!(
        line(|p| p.settings.performance_overlay = true),
        format!("{game}metal_hud=true")
    );
    let fast = format!("{game}env=FEX_X87REDUCEDPRECISION=1");
    assert_eq!(line(|p| p.settings.maths = Maths::Fast), fast);
    assert_eq!(line(|p| p.class = ProgramClass::Game), "");
    assert_eq!(
        line(|p| p.settings.maths = Maths::Exact),
        format!("{game}env=FEX_X87REDUCEDPRECISION=")
    );
    let env = line(|p| p.settings.env = [("A".into(), "1;2\n%".into()), ("B".into(), String::new())].into());
    assert_eq!(env, format!("{game}env=A=1%3B2%0A%25;env=B="));
}

#[test]
fn added_dlls_count_more_than_the_engines() {
    let mut b = bottle(vec![program(r"C:\Game\Launcher.exe")]);
    let added = |dlls: &[&str], gone_in| Addition {
        id: AdditionId::new(),
        kind: AdditionKind::Files,
        name: "files".into(),
        program: Some(b.programs[0].id),
        by: AddedBy::Person,
        date: 0,
        size: 0,
        files: 1,
        dlls: dlls.iter().map(|d| d.to_string()).collect(),
        kept: vec![],
        tree: 1,
        gone_in,
    };
    b.additions = vec![
        added(&["msvcp140.dll", "a;b=c.dll", "fmod.dll"], None),
        added(&["fmod.dll"], None),
        added(&["old.dll"], Some(2)),
    ];
    let native = "dll_overrides=fmod=n,b;dll_overrides=msvcp140=n,b";
    let rule = EVERYBODY.replace("mshtml=default", &format!("mshtml=default;{native}"));
    assert_eq!(text(&b).unwrap(), rule);
    b.kind = BottleKind::Steam;
    assert_eq!(text(&b).unwrap(), EVERYBODY);
}

#[test]
fn a_steam_game_goes_by_its_number() {
    let mut p = program("");
    p.target = Target::SteamGame { app_id: 440 };
    p.settings.graphics = Graphics::Alternative;
    let mut b = bottle(vec![p]);
    b.kind = BottleKind::Steam;
    assert_eq!(text(&b).unwrap(), format!("{EVERYBODY}\nexe=steam:440;dxgi=mullion"));
}

/// The engine's own arguments for it stay.
#[test]
fn the_web_part_of_steam_gets_what_the_engine_needs() {
    let mut b = bottle(vec![program(r"G:\Steam\steam.exe")]);
    for release in crate::releases() {
        let rules = |b: &BottleFile| super::text(b, release, &Shown::default()).unwrap();
        b.kind = BottleKind::Program;
        assert!(!rules(&b).contains(STEAM_WEB), "{:?}", release.id);
        b.kind = BottleKind::Steam;
        let table = Table::parse_strict(&rules(&b)).unwrap();
        let web = table.rules().iter().find(|r| r.exe().as_str() == STEAM_WEB);
        let given: Vec<_> = web.iter().flat_map(|r| r.arguments()).map(Argument::as_str).collect();
        assert_eq!(given, release.steam_web, "{:?}", release.id);
        assert!(web.is_none_or(|r| r.arguments_override().is_none()));
    }
}

/// The library of RPG Maker VX Ace writes code while it runs.
#[test]
fn games_of_rpg_maker_vx_ace_get_what_the_engine_needs() {
    let mut on_steam = program("");
    on_steam.target = Target::SteamGame { app_id: 440 };
    for (game, exe) in [(program(r"C:\Games\Game.exe"), "Game.exe"), (on_steam, "steam:440")] {
        let shown = Shown {
            rgss3: Some(game.target.clone()),
            ..Shown::default()
        };
        let b = bottle(vec![game, program(r"C:\editor.exe")]);
        for release in crate::releases() {
            let usual = super::text(&b, release, &Shown::default()).unwrap();
            assert_eq!(usual, EVERYBODY);
            let own = match release.id.0.as_str() {
                "mach9-0.9.0-rc.1" => format!("{EVERYBODY}\nexe={exe};env=FEX_SMCCHECKS=full"),
                _ => usual,
            };
            assert_eq!(super::text(&b, release, &shown).unwrap(), own, "{:?}", release.id);
        }
    }
}

/// Without it 64-bit programs count wrongly after a callback, and in some games Down acts as if it was held. On a processor
/// that lacks the feature the emulator would use it all the same, and every result would be wrong.
#[test]
fn every_program_counts_as_it_asked_to() {
    let mut b = bottle(vec![program(r"C:\Games\Game.exe"), program(r"C:\editor.exe")]);
    for kind in [BottleKind::Program, BottleKind::Steam] {
        b.kind = kind;
        for release in crate::releases() {
            for afp in [true, false] {
                let shown = Shown {
                    afp,
                    ..Shown::default()
                };
                let table = Table::parse_strict(&super::text(&b, release, &shown).unwrap()).unwrap();
                for exe in ["Game.exe", "a launcher's child.exe", STEAM_WEB] {
                    let given = table.preview(exe, &VersionInfo::default());
                    let expected = afp.then_some(Some("enableafp"));
                    assert_eq!(given.env_value(PROCESSOR), expected, "{:?} {exe}", release.id);
                }
            }
        }
    }
}

#[test]
fn high_resolution_scales_programs_that_do_not() {
    let mut b = bottle(vec![]);
    b.high_resolution = true;
    let table = Table::parse_strict(&text(&b).unwrap()).unwrap();
    assert_eq!(table.to_string().matches("dpi_aware=default").count(), 1);
    assert_eq!(table.preview("a.exe", &VersionInfo::default()).dpi_aware(), None);
    b.high_resolution = false;
    let table = Table::parse_strict(&text(&b).unwrap()).unwrap();
    assert_eq!(table.preview("a.exe", &VersionInfo::default()).dpi_aware(), Some(true));
}

/// What the engine makes of the text, its built-in rules included.
#[test]
fn the_engine_agrees() {
    let mut game = program(r"C:\game.exe");
    game.class = ProgramClass::Game;
    game.settings.graphics = Graphics::Compatible;
    let b = bottle(vec![game, program(r"C:\editor.exe")]);
    let game = seen(&b, "GAME.EXE");
    assert_eq!(
        (game.dxgi(), game.d3d9(), game.d3d8()),
        (Some(Dxgi::Wined3d), Some(D3d9::Wined3d), Some(D3d8::Wined3d))
    );
    assert_eq!(game.env_value(REDUCED_PRECISION), Some(Some("1")));
    let other = seen(&b, "other.exe");
    assert_eq!(other.dxgi(), Some(Dxgi::Dxmt));
    assert_eq!(other.env_value(REDUCED_PRECISION), Some(Some("1")));
}

#[test]
fn a_program_that_counts_with_more_digits_gets_them() {
    let calculator = Shown {
        exact: r"C:\sums.exe",
        ..Shown::default()
    };
    let look = |b: &BottleFile, exe: &str| {
        let table = Table::parse_strict(&super::text(b, newest(), &calculator).unwrap()).unwrap();
        let seen = table.preview(exe, &VersionInfo::default());
        seen.env_value(REDUCED_PRECISION).flatten().map(str::to_owned)
    };
    let (exact, fast) = (None, Some("1".to_owned()));
    let mut b = bottle(vec![program(r"C:\sums.exe")]);
    assert_eq!(look(&b, "sums.exe"), exact);
    assert_eq!(look(&b, "started-by-it.exe"), fast, "it may be a game");
    b.programs[0].settings.maths = Maths::Fast;
    assert_eq!(look(&b, "sums.exe"), fast, "the person's choice");
    b.programs[0].settings.maths = Maths::Exact;
    assert_eq!(
        look(&b, "started-by-it.exe"),
        exact,
        "a choice holds for all that the only program starts"
    );
    b.programs[0].settings.maths = Maths::Automatic;
    b.programs[0].class = ProgramClass::Game;
    assert_eq!(look(&b, "sums.exe"), fast, "speed counts more for a game");
}

#[test]
fn what_the_only_program_starts_gets_its_settings() {
    let mut game = program(r"C:\Game.exe");
    game.class = ProgramClass::Game;
    game.settings.graphics = Graphics::Compatible;
    game.settings.hide_direct3d12 = true;
    game.settings.env.insert("A".into(), "1".into());
    let mut config = program(r"C:\config.exe");
    config.shown = false;
    let b = bottle(vec![game, config]);
    for exe in ["Game.exe", "Game-Win64-Shipping.exe"] {
        let seen = seen(&b, exe);
        assert_eq!(seen.dxgi(), Some(Dxgi::Wined3d), "{exe}");
        assert_eq!(seen.env_value("A"), Some(Some("1")), "{exe}");
        assert_eq!(seen.env_value(REDUCED_PRECISION), Some(Some("1")), "{exe}");
        assert!(
            seen.dll_overrides
                .iter()
                .any(|d| d.as_str() == "d3d12core,nvapi64,nvngx="),
            "{exe}"
        );
    }
}

/// Several shortcuts to one program are several entries, and the engine cannot tell them apart.
#[test]
fn entries_with_the_same_exe_agree() {
    let mut game = program(r"C:\Game\game.exe");
    game.class = ProgramClass::Game;
    game.settings.maths = Maths::Exact;
    let mut windowed = program(r"C:\Game\GAME.EXE");
    windowed.class = ProgramClass::Game;
    windowed.shown = false;
    windowed.settings.graphics = Graphics::Alternative;
    for programs in [vec![game.clone(), windowed.clone()], vec![windowed, game]] {
        let b = bottle(programs);
        assert_eq!(text(&b).unwrap().lines().count(), 2);
        let seen = seen(&b, "game.exe");
        assert_eq!(seen.env_value(REDUCED_PRECISION), Some(None));
        assert_eq!(seen.dxgi(), Some(Dxgi::Mullion));
    }
}

#[test]
fn names_keep_every_character() {
    for name in [
        "a;b%3B=c.exe",
        "Größe & Co, ü.exe",
        "日本語 #1.exe",
        " x .exe",
        "it's.exe",
    ] {
        let mut p = program(&format!("C:\\{name}"));
        p.settings.graphics = Graphics::Alternative;
        let b = bottle(vec![p, program(r"C:\other.exe")]);
        assert_eq!(seen(&b, name).dxgi(), Some(Dxgi::Mullion), "{name}");
        assert_eq!(seen(&b, "x.exe").dxgi(), Some(Dxgi::Dxmt), "{name}");
    }
}

#[test]
fn variables_of_the_engine_are_refused() {
    let allowed = ["DOTNET_ROOT", "MESA_X", "SDL_GAMECONTROLLERCONFIG", "Homework"];
    let refused = [
        "WINEPREFIX",
        "winedebug",
        "FEX_X",
        "DYLD_INSERT_LIBRARIES",
        "MTL_HUD_ENABLED",
        "OPENCROSS_REQUESTS",
        "Home",
        "PATH",
        "TMPDIR",
        "USER",
        "LOGNAME",
        "CFFIXED_USER_HOME",
        "",
        "A=B",
        "A\nB",
        "A\0",
    ];
    for name in allowed {
        assert!(env_name_allowed(name), "{name}");
    }
    for name in refused {
        assert!(!env_name_allowed(name), "{name}");
        let mut p = program(r"C:\a.exe");
        p.settings.env.insert(name.into(), "1".into());
        assert_eq!(text(&bottle(vec![p])).unwrap_err().code, Code::BadData, "{name}");
    }
}

#[test]
fn a_target_cannot_name_everything() {
    for path in [r"C:\*", r"C:\steam:1", r"C:\", ""] {
        assert_eq!(
            text(&bottle(vec![program(path)])).unwrap_err().code,
            Code::BadData,
            "{path}"
        );
    }
}

/// Each release gets only words that its own rules know, and what it lacks itself.
#[test]
fn a_release_gets_what_it_knows() {
    let release = |id: &str| crate::release(&EngineId(id.into())).unwrap();
    let (new, old) = (release("mach9-0.9.0-rc.1"), release("mach9-0.4.0"));
    let microsofts = Shown {
        microsofts: true,
        ..Shown::default()
    };
    let with = |release: &Release, graphics: Graphics| {
        let mut game = program(r"C:\game.exe");
        game.settings.graphics = graphics;
        let b = bottle(vec![game, program(r"C:\editor.exe")]);
        super::text(&b, release, &microsofts).unwrap()
    };
    let both = "dxgi=wined3d;d3d9=wined3d";
    let hidden = "dll_overrides=d3d12core,nvapi64,nvngx=";
    let runtime = visual_cpp::PREFERRED;
    let everybody = EVERYBODY.replace(";env", &format!(";dll_overrides={runtime};env"));
    let game = "exe=game.exe;";
    assert_eq!(
        with(new, Graphics::Compatible),
        format!("{EVERYBODY}\n{game}{both};d3d8=wined3d;{hidden}")
    );
    assert_eq!(
        with(old, Graphics::Compatible),
        format!("{everybody}\n{game}{both};{hidden}")
    );
    assert_eq!(
        with(new, Graphics::Alternative),
        format!("{EVERYBODY}\n{game}dxgi=mullion")
    );
    assert_eq!(with(old, Graphics::Alternative), everybody, "it has no such graphics");
    let mut game = program(r"C:\game.exe");
    game.settings.graphics = Graphics::Alternative;
    game.settings.hide_direct3d12 = true;
    let without = |release: &Release| super::text(&bottle(vec![game.clone()]), release, &Shown::default()).unwrap();
    assert!(without(new).contains("dxgi=mullion;dll_overrides=d3d12,d3d12core="));
    assert!(without(old).contains(";dll_overrides=d3d12core=") && !without(old).contains("mullion"));
    let mono = "\nexe=rundll32.exe;dll_overrides=mscoree=default";
    let template = "exe=*;dll_overrides=winemac.drv=;dll_overrides=mshtml=default";
    assert_eq!(template_text(new).unwrap(), template);
    assert_eq!(template_text(old).unwrap(), format!("{template}{mono}"));
}
