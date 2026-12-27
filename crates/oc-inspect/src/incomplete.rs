//! Parts that a program cannot start without and that its imports do not name: the data its engine expects beside it. This is
//! how a program looks that was taken out of its folder.

use crate::{bundle, folder, libraries};
use oc_model::Result;
use std::path::Path;

/// The names of such files and folders that are missing. Only what is certain.
pub fn missing_parts(program: &Path) -> Result<Vec<String>> {
    let (Some(place), Some(stem)) = (program.parent(), program.file_stem().and_then(|s| s.to_str())) else {
        return Ok(Vec::new());
    };
    let imports = crate::pe_info(program)?.imports;
    let mut missing = Vec::new();
    let data = format!("{stem}_Data");
    if imports.iter().any(|dll| dll == "unityplayer.dll") && !folder::folders(place).contains_key(&data.to_lowercase())
    {
        missing.push(data);
    }
    if libraries::unreal_game(program).is_none() {
        missing.extend(libraries::named_by_starter(program));
    }
    if bundle::needs_its_library(program)? {
        let files = folder::files(place);
        let library = format!("{stem}.dll");
        // A program that was given another name still knows the one of its library.
        let has_another = files.keys().any(|name| name.ends_with(".runtimeconfig.json"));
        if !has_another && !files.contains_key(&library.to_lowercase()) {
            missing.push(library);
        }
    }
    Ok(missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        samples::Pe,
        source::in_utf16,
        {Around, needs, whole_info},
    };
    use std::fs;

    struct Place(tempfile::TempDir);
    impl Place {
        fn new(files: &[(&str, Vec<u8>)]) -> Self {
            let place = Self(tempfile::tempdir().unwrap());
            for (name, data) in files {
                let path = place.0.path().join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, data).unwrap();
            }
            place
        }
        fn missing(&self, program: &str) -> Vec<String> {
            missing_parts(&self.0.path().join(program)).unwrap()
        }
    }

    #[test]
    fn a_unity_game_without_its_data() {
        let game = Pe {
            imports: vec!["UnityPlayer.dll".into()],
            ..Pe::default()
        }
        .build();
        let place = Place::new(&[("Rocket.exe", game.clone())]);
        assert_eq!(place.missing("Rocket.exe"), ["Rocket_Data"]);
        let place = Place::new(&[("Rocket.exe", game), ("rocket_data/a", vec![])]);
        assert!(place.missing("Rocket.exe").is_empty());
    }

    #[test]
    fn unreals_starter_without_the_game() {
        let mut starter = Pe::named("BootstrapPackagedGame", "BootstrapPackagedGame");
        let path = r"Rocket\Binaries\Win64\Game-Win64-Shipping.exe";
        starter.numbered_data = vec![(201, in_utf16(&format!("{path}\0")))];
        let starter = starter.build();
        let place = Place::new(&[("Play.exe", starter.clone())]);
        assert_eq!(place.missing("Play.exe"), [path]);
        let game = Pe {
            imports: vec!["d3d12.dll".into()],
            ..Pe::default()
        };
        let place = Place::new(&[
            ("Play.exe", starter),
            ("Rocket/binaries/Win64/Game-Win64-Shipping.exe", game.build()),
        ]);
        assert!(place.missing("Play.exe").is_empty());
        // The name of the starter has nothing in common with that of the game.
        let play = place.0.path().join("Play.exe");
        assert!(whole_info(&play).unwrap().imports.contains(&"d3d12.dll".into()));
        let around = Around {
            root: place.0.path(),
            folders: &[],
            has: &|dll, _| dll == "kernel32.dll",
        };
        assert_eq!(needs(&play, &around).unwrap()[0].dll, "d3d12.dll");
    }

    #[test]
    fn a_dotnet_program_without_its_library() {
        let host = |place| Pe {
            overlay: bundle::mark_at(place),
            ..Pe::default()
        };
        let place = Place::new(&[("Tool.exe", host(0).build()), ("Whole.exe", host(5000).build())]);
        assert_eq!(place.missing("Tool.exe"), ["Tool.dll"]);
        assert!(place.missing("Whole.exe").is_empty());
        let place = Place::new(&[("Renamed.exe", host(0).build()), ("Tool.runtimeconfig.json", vec![])]);
        assert!(place.missing("Renamed.exe").is_empty());
    }

    #[test]
    fn other_programs_miss_nothing() {
        let place = Place::new(&[("a.exe", crate::samples::program())]);
        assert!(place.missing("a.exe").is_empty());
    }
}
