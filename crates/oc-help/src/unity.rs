//! What Unity's own log tells about its games, beyond ours. Many games are made with it.

/// Where a game made with Unity writes its log at each start, below the person's `AppData\LocalLow`. `app_info`: the text of
/// `<program without .exe>_Data\app.info` beside the program, which holds the names of the maker and of the game.
pub fn unity_log(app_info: &str) -> Option<String> {
    let mut names = app_info.trim_start_matches('\u{feff}').lines().map(folder);
    Some(format!(r"{}\{}\Player.log", names.next()??, names.next()??))
}

/// Unity's name for a folder: what Windows does not allow in one is replaced. None when it would lead somewhere else.
fn folder(name: &str) -> Option<String> {
    let name = name.trim().replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_");
    (!name.trim_end_matches('.').is_empty() && !name.contains(char::is_control)).then_some(name)
}

/// Unity asks for each picture of a film and gets none: the film stays away, and some games wait for its end. It comes from
/// the usual graphics and from the alternative ones, with films in H.264. The compatible ones make Unity decode by itself.
pub(crate) fn misses_its_film(line: &str) -> bool {
    line.starts_with("Got null handle from IDXGIResource::GetSharedHandle")
}

/// It could not start any graphics. It says so in a small window and waits.
pub(crate) fn has_no_graphics(line: &str) -> bool {
    line.starts_with("InitializeEngineGraphics failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_lies_under_the_two_names() {
        let at = |text| unity_log(text);
        assert_eq!(
            at("True Bigger\nLittle Chef").as_deref(),
            Some(r"True Bigger\Little Chef\Player.log")
        );
        assert_eq!(
            at("\u{feff}A/B\r\nWho: The?\r\n").as_deref(),
            Some(r"A_B\Who_ The_\Player.log")
        );
        for wrong in ["", "only one", "..\nx", "x\n..", "a\n\nb", "a\u{7}\nb"] {
            assert_eq!(at(wrong), None, "{wrong:?}");
        }
    }
}
