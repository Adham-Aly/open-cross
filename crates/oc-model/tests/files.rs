//! The files on disk read back as written.

use oc_model::*;
use serde::{Serialize, de::DeserializeOwned};
use std::fmt::Debug;

fn round_trip<T: DeserializeOwned + Serialize + PartialEq + Debug>(value: &T) {
    let text = toml::to_string(value).unwrap();
    assert_eq!(&toml::from_str::<T>(&text).unwrap(), value, "{text}");
}

/// Reads an example, checks that the type keeps every field in it, and round-trips it.
fn example<T: DeserializeOwned + Serialize + PartialEq + Debug>(text: &str) -> T {
    let value: T = toml::from_str(text).unwrap();
    let written: toml::Table = toml::to_string(&value).unwrap().parse().unwrap();
    contains(
        &toml::Value::Table(written),
        &toml::Value::Table(text.parse().unwrap()),
        "",
    );
    round_trip(&value);
    value
}

fn contains(written: &toml::Value, example: &toml::Value, at: &str) {
    match (written, example) {
        (toml::Value::Table(w), toml::Value::Table(e)) => {
            for (key, value) in e {
                contains(
                    w.get(key).unwrap_or_else(|| panic!("{at}.{key} is lost")),
                    value,
                    &format!("{at}.{key}"),
                );
            }
        }
        (toml::Value::Array(w), toml::Value::Array(e)) => {
            assert_eq!(w.len(), e.len(), "{at}");
            w.iter().zip(e).for_each(|(w, e)| contains(w, e, at));
        }
        _ => assert_eq!(written, example, "{at}"),
    }
}

#[test]
fn examples_round_trip() {
    example::<Settings>(include_str!("examples/settings.toml"));
    example::<Receipt>(include_str!("examples/receipt.toml"));
    example::<JobFile>(include_str!("examples/job.toml"));
    example::<SessionFile>(include_str!("examples/session.toml"));
    example::<LauncherFile>(include_str!("examples/launcher.toml"));
    let bottle: BottleFile = example(include_str!("examples/bottle.toml"));
    assert_eq!(
        bottle.programs[0].target,
        Target::Windows {
            path: r"C:\Program Files\Notepad++\notepad++.exe".into()
        }
    );
}

#[test]
fn a_full_bottle_round_trips() {
    let mut bottle: BottleFile = toml::from_str(include_str!("examples/bottle.toml")).unwrap();
    bottle.previous_tree = None;
    bottle.runtimes.insert("vc2022".into(), 2);
    let program = &mut bottle.programs[0];
    program.args = vec!["a b".into(), "\"q\"".into()];
    program.fixes = vec![FixId::AddRuntime, FixId::UseDirect3d11];
    program.settings.env.insert("A".into(), "1".into());
    let game = ProgramEntry {
        id: ProgramId::new(),
        target: Target::SteamGame { app_id: 440 },
        ..program.clone()
    };
    bottle.programs.push(game);
    round_trip(&bottle);
}

#[test]
fn what_is_known_about_starts_round_trips() {
    let remedy = |id| Remedy { id, runtime: None };
    let failure = StartFailure {
        said: None,
        exception: Some(0xc06d_007e),
        place: Some("unityplayer.dll+0x1c2f30".into()),
        cause: Cause::MissingDll {
            dll: "fmod.dll".into(),
            needed_by: None,
            delayed: true,
        },
    };
    round_trip(&StartNotes {
        opening: 7,
        settings: "ab".into(),
        stuck: true,
        no_window: true,
        no_picture: true,
        hung: true,
        again: true,
        stalled: Some(Stall::Updating),
        remedy: Some(remedy(FixId::AlternativeGraphics)),
        failure: Some(failure.clone()),
        missing: vec!["fmod.dll".into()],
        not_added: Some(NotAdded {
            code: Code::DiskFull,
            params: [("free".to_owned(), "60 MB".to_owned())].into(),
        }),
    });
    round_trip(&StartNotes {
        failure: Some(StartFailure {
            said: None,
            cause: Cause::Crash,
            ..failure
        }),
        ..StartNotes::default()
    });
    round_trip(&StartFile {
        schema: 1,
        files: "cd".into(),
        proven: vec!["ab".into()],
        announce: Some(Graphics::Compatible),
        asked_for_picture: true,
        trial: Some(Trial {
            opening: 7,
            number: 1,
            step: TrialStep::Planned,
            since: 8,
            remedy: Remedy {
                id: FixId::AddRuntime,
                runtime: Some("vc2022".into()),
            },
            files: vec!["/Users/me/a.txt".into()],
        }),
        wish: Some(remedy(FixId::CompatibleGraphics)),
        failed: vec![remedy(FixId::UseDirect3d11)],
        declined: vec![remedy(FixId::StandardSync)],
        full_screen: Some(true),
        keeps_full_screen: true,
        wrong: vec![r"C:\Fx\setup.exe".into()],
        chosen_at: 9,
        tried: vec![Tried {
            remedy: remedy(FixId::ExactMaths),
            at: 10,
            settings: "ab".into(),
        }],
        no_help: vec![FixId::ExactMaths],
        used_up: "ab".into(),
    });
}

#[test]
fn a_bottle_that_has_moved_round_trips() {
    // From a version that knew nothing of it.
    let mut b: BottleFile = toml::from_str(include_str!("examples/bottle.toml")).unwrap();
    assert!(b.moved.is_empty() && b.failed_move.is_none() && b.programs[0].set_by_fix.is_none());
    b.failed_move = Some(FailedMove {
        to: EngineId("mach9-2".into()),
        code: Code::DiskFull,
        detail: "x".into(),
        params: [("need".into(), "3 GB".into())].into(),
    });
    b.programs[0].set_by_fix = Some(SetByFix {
        graphics: Some(Replaced {
            before: Graphics::Automatic,
            after: Graphics::Compatible,
        }),
        fast_sync: Some(Replaced {
            before: true,
            after: false,
        }),
        ..SetByFix::default()
    });
    let first = b.live_tree;
    b.previous_tree = Some(first);
    b.go_on_with(first + 1, first, 7);
    round_trip(&b);

    // What an install brought is known by the tree it came with, however often that has moved since.
    b.go_on_with(first + 2, first + 1, 9);
    assert_eq!((b.live_tree, b.installs_of(b.live_tree)), (first + 2, first));
    assert_eq!([first, first + 1, first + 2].map(|t| b.moved_at(t)), [0, 0, 9]);
    assert!(b.is_from_before_move(first) && !b.is_from_before_move(first + 2));
}

#[test]
fn unknown_fields_are_ignored() {
    let text = format!("later = 1\n{}", include_str!("examples/settings.toml"));
    toml::from_str::<Settings>(&text).unwrap();
}

#[test]
fn problems_round_trip() {
    round_trip(&ProblemFile {
        schema: 1,
        bottle: BottleId::new(),
        program: ProgramId::new(),
        code: Code::Unsupported16Bit,
        detail: "x".into(),
        params: [("name".into(), "7-Zip".into())].into(),
    });
}

#[test]
fn launch_plans_round_trip_as_json() {
    let plan = LaunchPlan {
        program: "/engine/wine".into(),
        args: vec!["a b".into()],
        env: [("K".into(), "V".into())].into(),
        cwd: "/".into(),
        sandbox: SandboxSpec {
            engine: "/e".into(),
            tree: "/t".into(),
            rules: "/r".into(),
            helper: "/h".into(),
            requests: "/q".into(),
            read_only: vec!["/a".into()],
            read_write: vec!["/b".into()],
            launcher: Some("/l".into()),
            faces: Some("/f".into()),
            loader: Some("/f/w".into()),
        },
    };
    let text = serde_json::to_string(&plan).unwrap();
    assert_eq!(serde_json::from_str::<LaunchPlan>(&text).unwrap(), plan);
}

#[test]
fn names_match_the_files() {
    assert_eq!(FixId::UseDirect3d11.to_string(), "use-direct3d11");
    assert_eq!("alternative".parse(), Ok(Graphics::Alternative));
    assert_eq!("exact".parse(), Ok(Maths::Exact));
    assert!("nonsense".parse::<FixId>().is_err());
}

#[test]
fn safe_names_are_one_plain_component() {
    for (name, safe) in [
        ("Notepad++", "Notepad++"),
        ("a/b:c", "a-b-c"),
        ("../../x", "-..-x"),
        ("..", "Program"),
        ("", "Program"),
        (" . \n", "Program"),
        ("..hidden", "hidden"),
        ("a\0b\n ", "ab"),
    ] {
        assert_eq!(safe_name(name), safe, "{name:?}");
    }
    assert_eq!(safe_name(&"x".repeat(500)).len(), 100);
    assert_eq!(safe_name(&"名".repeat(500)).len(), 198);
}

#[test]
fn numbers_and_texts_of_windows_files() {
    use bytes::*;
    let data = [1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!((u16_at(&data, 6), u32_at(&data, 4)), (Some(0x0807), Some(0x0807_0605)));
    assert_eq!(u64_at(&data, 0), Some(0x0807_0605_0403_0201));
    assert_eq!(
        (u16_at(&data, 7), u32_at(&data, 5), u64_at(&data, usize::MAX)),
        (None, None, None)
    );
    assert_eq!(utf16(b"a\0\x00\xd8b\0\0\0c\0"), "a\u{fffd}b");
    assert_eq!(western(b"Caf\xe9 \x80\x9f\xff"), "Café €Ÿÿ");
}
