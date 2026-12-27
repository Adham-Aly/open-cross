//! Start options that open a game in a window. Without them most games cover the whole screen at their first start.

use crate::paths;
use oc_inspect::GameEngine;
use oc_model::*;

/// Widths and heights that games know, the largest first.
const SIZES: [(u32, u32); 5] = [(2560, 1440), (1920, 1080), (1600, 900), (1280, 720), (1024, 576)];

/// Part of the screen that a new window may take, in percent. The rest is for its title bar, the menu bar and the Dock.
const PART: u32 = 90;

/// Whoever gives one of these has decided already.
const ABOUT_THE_WINDOW: [&str; 11] = [
    "screen-fullscreen",
    "screen-width",
    "screen-height",
    "window-mode",
    "popupwindow",
    "windowed",
    "fullscreen",
    "resx",
    "resy",
    "resolution",
    "maximized",
];

/// The engine of a game that can be asked to open in a window. Steam starts its games itself, and nobody can ask it that.
pub fn game_engine(l: &Layout, b: &BottleFile, p: &ProgramEntry) -> Option<GameEngine> {
    match &p.target {
        Target::Windows { path } => oc_inspect::game_engine(&paths::to_mac(b, l, b.live_tree, path)?),
        Target::SteamGame { .. } => None,
    }
}

/// `given`: the options it gets anyway. `first`: it has never shown a window; later the game has a size of its own.
/// `screen`: what Windows programs take for the size of the display.
///
/// Not to be asked for a program that keeps full screen ([`StartFile::keeps_full_screen`]).
pub fn window_options(engine: GameEngine, given: &[String], first: bool, screen: (u32, u32)) -> Vec<String> {
    if has_window_option(given) {
        return Vec::new();
    }
    let fits = |(width, height): &(u32, u32)| width * 100 <= screen.0 * PART && height * 100 <= screen.1 * PART;
    let size = SIZES.into_iter().find(fits).filter(|_| first);
    let mut options: Vec<String> = Vec::new();
    match (engine, size) {
        (GameEngine::Unity, size) => {
            options.extend(["-screen-fullscreen".into(), "0".into()]);
            if let Some((width, height)) = size {
                options.extend(["-screen-width".into(), width.to_string()]);
                options.extend(["-screen-height".into(), height.to_string()]);
            }
        }
        (GameEngine::Unreal, size) => {
            options.push("-windowed".into());
            if let Some((width, height)) = size {
                options.extend([format!("-ResX={width}"), format!("-ResY={height}")]);
            }
        }
        // Its games choose a size that suits them, and some are not wide.
        (GameEngine::Godot, _) => options.push("--windowed".into()),
    }
    options
}

/// Do these start options say how the window is to be?
pub fn has_window_option(given: &[String]) -> bool {
    given.iter().any(|option| is_about_the_window(option))
}

fn is_about_the_window(option: &str) -> bool {
    let Some(name) = option.strip_prefix('-') else {
        return false;
    };
    let name = name
        .trim_start_matches('-')
        .split('=')
        .next()
        .unwrap_or_default()
        .to_lowercase();
    ABOUT_THE_WINDOW.contains(&name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: (u32, u32) = (1512, 982);

    fn options(engine: GameEngine, first: bool, screen: (u32, u32)) -> String {
        window_options(engine, &[], first, screen).join(" ")
    }

    #[test]
    fn a_size_only_at_the_first_start() {
        let unity = "-screen-fullscreen 0 -screen-width 1280 -screen-height 720";
        assert_eq!(options(GameEngine::Unity, true, LAPTOP), unity);
        assert_eq!(options(GameEngine::Unity, false, LAPTOP), "-screen-fullscreen 0");
        assert_eq!(
            options(GameEngine::Unreal, true, LAPTOP),
            "-windowed -ResX=1280 -ResY=720"
        );
        assert_eq!(options(GameEngine::Unreal, false, LAPTOP), "-windowed");
        assert_eq!(options(GameEngine::Godot, true, LAPTOP), "--windowed");
    }

    #[test]
    fn the_size_follows_the_screen() {
        for (screen, wanted) in [
            ((3024, 1964), "-windowed -ResX=2560 -ResY=1440"),
            ((2560, 1440), "-windowed -ResX=1920 -ResY=1080"),
            ((1920, 1080), "-windowed -ResX=1600 -ResY=900"),
            ((800, 600), "-windowed"),
        ] {
            assert_eq!(options(GameEngine::Unreal, true, screen), wanted);
        }
    }

    #[test]
    fn the_persons_own_options_count() {
        for given in [
            "-screen-fullscreen",
            "-Windowed",
            "-ResX=800",
            "--fullscreen",
            "-window-mode",
        ] {
            assert!(
                window_options(GameEngine::Unity, &[given.into()], true, LAPTOP).is_empty(),
                "{given}"
            );
        }
        for given in ["windowed", r"C:\w", "-lang=en"] {
            assert!(
                !window_options(GameEngine::Unity, &[given.into()], true, LAPTOP).is_empty(),
                "{given}"
            );
        }
    }
}
