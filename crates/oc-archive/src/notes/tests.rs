use super::*;
use std::fs;

const NOTE: &str = r#"{"gameId": "1", "name": "Old Quest", "playTasks": [
    {"category": "document", "type": "FileTask", "path": "manual.pdf"},
    {"isPrimary": true, "type": "FileTask", "path": "DOSBOX\\dosbox.exe",
     "arguments": "-conf \"..\\quest.conf\" -noconsole", "workingDir": "dosbox"}]}"#;

fn game(note: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("Old Quest");
    fs::create_dir_all(game.join("DOSBox")).unwrap();
    fs::write(game.join("DOSBox/DOSBox.exe"), "").unwrap();
    fs::write(game.join("goggame-1.info"), note).unwrap();
    // Of an extra.
    fs::write(game.join("goggame-0.info"), r#"{"gameId": "0", "playTasks": []}"#).unwrap();
    dir
}

#[test]
fn a_note_names_program_arguments_and_folder() {
    for note in [NOTE.to_owned(), format!("\u{feff}{NOTE}")] {
        let dir = game(&note);
        let program = dir.path().join("Old Quest/DOSBox/DOSBox.exe");
        let start = noted_start(dir.path(), &program).unwrap();
        assert_eq!(start.arguments, r#"-conf "..\quest.conf" -noconsole"#);
        assert_eq!(start.work_dir, Path::new("Old Quest/DOSBox"));
        assert_eq!(noted_start(dir.path(), &dir.path().join("other.exe")), None);
        assert_eq!(
            crate::choose_program(dir.path(), "").unwrap(),
            crate::Choice::One(program)
        );
    }
}

#[test]
fn a_note_leads_nowhere_else() {
    let path = |path: &str| format!(r#"{{"playTasks": [{{"isPrimary": true, "path": "{path}"}}]}}"#);
    for note in [
        path(r"..\\..\\etc\\hosts"),
        path("/etc/hosts"),
        path(r"C:\\game.exe"),
        path("gone.exe"),
        path("DOSBox"),
        path("linked/hosts"),
        "{}".into(),
        "no json".into(),
    ] {
        let dir = game(&note);
        std::os::unix::fs::symlink("/etc", dir.path().join("Old Quest/linked")).unwrap();
        assert!(noted(dir.path()).is_none(), "{note}");
    }
}
