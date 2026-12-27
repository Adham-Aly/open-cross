//! The programs of a folder as a list in which a person finds the right one.

use super::*;
use oc_inspect::Redistributable;

const PROGRAM: &str = "Program";
/// Of so many rows it is found out whether they are games: that means reading their libraries as well.
const MOST_CLASSED: usize = 10;

/// A row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnProgram {
    pub path: PathBuf,
    /// Its place: "bin/x64", or empty when it lies at the top.
    pub place: String,
    /// What it calls itself, else its file name in good spelling.
    pub title: String,
    /// What it is, in plain words.
    pub description: String,
    /// The file has an icon of its own.
    pub has_icon: bool,
    /// The one that speaks for itself most: "Suggested". At most one is, and none when nothing speaks for one more than for
    /// another.
    pub is_best: bool,
    /// Belongs to those that are shown first. The rest are "Other files".
    pub is_likely: bool,
    /// Why it may not be the program. None for what may well be it.
    pub purpose: Option<Purpose>,
}

/// What to do about a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// There is nothing to ask.
    One(PathBuf),
    /// Which one is it? In the order in which they are shown.
    Ask(Vec<OwnProgram>),
    /// Nothing but Microsoft's installers for what programs need.
    Components(Vec<Redistributable>),
    None,
}

/// The question about an added folder. There is none when it holds a single program or a single installer.
/// `folder` and `title` are as for [`choose_program`].
pub fn programs_to_pick(folder: &Path, title: &str) -> Result<Pick> {
    let mut found = Found::in_folder(folder, title)?;
    let choice = found.choice()?;
    let others = found.components.len() + found.unread.len();
    Ok(match (choice, found.candidates.as_slice(), found.packages.as_slice()) {
        (Choice::Components(components), ..) => Pick::Components(components),
        (Choice::None, ..) => Pick::None,
        // The batch file that starts it, or itself. Packages beside it do not count: they are its parts.
        (Choice::One(best), [only], _) if others == 0 => match has_extension(&best, &["msi"]) {
            true => Pick::One(only.path.clone()),
            false => Pick::One(best),
        },
        (Choice::Ask(_), [only], _) if others == 0 => Pick::One(only.path.clone()),
        (Choice::One(best), [], [_]) if others == 0 => Pick::One(best),
        _ => Pick::Ask(rows(found, folder)),
    })
}

/// Every program in a folder: the best one, the likely ones, then the others.
pub fn own_programs(folder: &Path, title: &str) -> Result<Vec<OwnProgram>> {
    Ok(rows(Found::in_folder(folder, title)?, folder))
}

/// The same for some files of the folder, such as those that an installer made shortcuts to.
pub fn offered(files: &[PathBuf], folder: &Path, title: &str) -> Vec<OwnProgram> {
    rows(Found::of(files.to_vec(), &[], folder, title), folder)
}

/// One file: what it is, and why it may not be the program.
pub fn about_program(file: &Path, folder: &Path, title: &str) -> Result<OwnProgram> {
    let rows = offered(&[file.to_owned()], folder, title);
    let none = || OcError::new(Code::NotAWindowsFile, format!("{} is no program", file.display()));
    rows.into_iter().next().ok_or_else(none)
}

fn rows(found: Found, folder: &Path) -> Vec<OwnProgram> {
    let (choice, is_tie) = found.judge();
    let kept = found.competing();
    let (best, asked) = match (noted(folder), choice) {
        (Some(noted), _) => (Some(noted.program), vec![]),
        (None, Choice::One(best)) => (Some(best), vec![]),
        (None, Choice::Ask(asked)) => (asked.first().filter(|_| !is_tie.0).cloned(), asked),
        (None, Choice::Components(_) | Choice::None) => (None, vec![]),
    };
    let mut all: Vec<(u8, i32, OwnProgram)> = vec![];
    let starter = found.starter.map(|(starter, _)| starter);
    for mut candidate in found.candidates.into_iter().chain(starter) {
        // A batch file is no variant, even with the name of a program: it starts it in a way of its own.
        let is_other = |k: &&Candidate| k.path != candidate.path && has_extension(&k.path, &["exe"]);
        let is_kept = kept.iter().any(|k| k.path == candidate.path);
        if candidate.purpose.is_none() && !is_kept && kept.iter().filter(is_other).any(|k| k.is_variant_of(&candidate))
        {
            candidate.purpose = Some(Purpose::Variant);
        }
        all.push((
            group(candidate.purpose),
            candidate.score,
            OwnProgram::of(candidate, folder),
        ));
    }
    let installer = Some(Purpose::Installer);
    all.extend(found.packages.into_iter().map(|p| {
        let words = format!("Set-up for {}", p.title);
        (
            group(installer),
            0,
            OwnProgram::plain(&p.path, folder, installer, words),
        )
    }));
    all.extend(found.components.into_iter().map(|c| {
        let component = Some(Purpose::Component);
        (
            group(component),
            0,
            OwnProgram::plain(&c.path, folder, component, set_up_for(&c)),
        )
    }));
    all.extend(found.unread.into_iter().map(|path| {
        let purpose = purpose_of(stem_of(&path), &[]);
        let words = purpose.map(words_for).unwrap_or(PROGRAM).to_owned();
        // Too deep or too many to be the one.
        (4, 0, OwnProgram::plain(&path, folder, purpose, words))
    }));
    all.extend(found.unusable.into_iter().map(|(path, e)| {
        let words = match e.code {
            Code::Unsupported16Bit => "Made for DOS or an early Windows, cannot be opened",
            Code::UnsupportedArm32 => "Made for old ARM devices, cannot be opened",
            _ => "Damaged, or not a Windows program",
        };
        let unusable = Some(Purpose::Unusable);
        (
            group(unusable),
            0,
            OwnProgram::plain(&path, folder, unusable, words.into()),
        )
    }));
    for (.., row) in &mut all {
        let can_be_it = matches!(
            row.purpose,
            None | Some(Purpose::Launcher | Purpose::Console | Purpose::Installer)
        );
        row.is_best = can_be_it && best.as_ref() == Some(&row.path);
        row.is_likely = row.is_best
            || matches!(row.purpose, None | Some(Purpose::Launcher))
            || row.purpose == installer && asked.contains(&row.path);
    }
    all.sort_by_cached_key(|(group, score, row)| {
        let depth = row.path.components().count();
        (
            !row.is_best,
            !row.is_likely,
            *group,
            Reverse(*score),
            depth,
            row.path.clone(),
        )
    });
    let mut rows: Vec<OwnProgram> = all.into_iter().map(|(.., row)| row).collect();
    let nameless = rows
        .iter_mut()
        .filter(|row| row.is_likely && row.description == PROGRAM);
    for row in nameless.take(MOST_CLASSED).filter(|row| is_game(&row.path)) {
        row.description = "Game".into();
    }
    rows
}

/// May a person be told that this is a game? Only what draws like one, and not with a framework for the windows of
/// applications, which do that too.
pub(crate) fn is_game(program: &Path) -> bool {
    const FRAMEWORKS: [&str; 2] = ["qt5", "qt6"];
    /// Beside every program made with Electron or Chromium.
    const CHROMIUM: &str = "chrome_100_percent.pak";
    let has_framework = |pe: &PeInfo| {
        let is_one = |dll: &String| FRAMEWORKS.iter().any(|start| dll.starts_with(start));
        pe.imports.iter().any(is_one) || program.with_file_name(CHROMIUM).exists()
    };
    oc_inspect::whole_info(program)
        .is_ok_and(|pe| oc_inspect::class_of(&pe) == ProgramClass::Game && !has_framework(&pe))
}

/// Which come first.
fn group(purpose: Option<Purpose>) -> u8 {
    match purpose {
        None => 0,
        Some(Purpose::Launcher) => 1,
        Some(Purpose::Settings | Purpose::Editor) => 2,
        Some(Purpose::Variant) => 3,
        Some(Purpose::Server | Purpose::Console) => 4,
        Some(Purpose::Unusable) => 6,
        Some(_) => 5,
    }
}

impl OwnProgram {
    fn plain(path: &Path, folder: &Path, purpose: Option<Purpose>, description: String) -> Self {
        let place = path.parent().and_then(|p| p.strip_prefix(folder).ok());
        Self {
            path: path.to_owned(),
            place: place.unwrap_or(Path::new("")).to_string_lossy().into_owned(),
            title: name_of(path).to_owned(),
            description,
            has_icon: false,
            is_best: false,
            is_likely: false,
            purpose,
        }
    }

    fn of(c: Candidate, folder: &Path) -> Self {
        let has_icon = c.has_icon;
        let description = describe(&c);
        Self {
            title: c.title,
            has_icon,
            ..Self::plain(&c.path, folder, c.purpose, description)
        }
    }
}

/// Its own words where they tell something, else what kind of file it is.
fn describe(c: &Candidate) -> String {
    let kind = match c.purpose {
        Some(Purpose::Installer) => return format!("Set-up for {}", c.title),
        Some(Purpose::Variant) if c.arch == Arch::X86 => return "The same program for 32-bit Windows".into(),
        Some(Purpose::Variant) if c.arch == Arch::Arm64 => return "The same program for ARM processors".into(),
        Some(purpose) => words_for(purpose),
        None if has_extension(&c.path, &["bat", "cmd"]) => "Starts the program with its own settings",
        None => PROGRAM,
    };
    // What these say about themselves is for their makers: "Setup/Uninstall", "createdump".
    let is_plain = matches!(
        c.purpose,
        Some(
            Purpose::Uninstaller
                | Purpose::CrashReporter
                | Purpose::Updater
                | Purpose::Testing
                | Purpose::Variant
                | Purpose::Unusable
        )
    );
    // The texts of a framework, such as "BootstrapPackagedGame", are not about the program.
    let is_about_it = [&c.product, &c.description]
        .iter()
        .any(|text| resembles(&words(text), &words(&c.title)));
    let says_more = is_about_it && !c.description.is_empty() && !c.description.eq_ignore_ascii_case(&c.title);
    match says_more && !is_plain {
        true => c.description.clone(),
        false => kind.into(),
    }
}

fn words_for(purpose: Purpose) -> &'static str {
    match purpose {
        Purpose::Launcher => "Launcher",
        Purpose::Settings => "Settings",
        Purpose::Editor => "Editor",
        Purpose::Server => "Server",
        Purpose::Installer => "Set-up",
        Purpose::Uninstaller => "Uninstaller",
        Purpose::Updater => "Updater",
        Purpose::CrashReporter => "Crash reporter",
        Purpose::Helper => "Helper for the program",
        Purpose::Component => "Part that programs need",
        Purpose::Console => "Command-line tool",
        Purpose::Testing => "Test version for its makers",
        Purpose::Variant => "Another version of the same program",
        Purpose::Unusable => "Cannot be opened",
    }
}

/// "Set-up for Microsoft Visual C++ 2022 (64-bit)".
pub(crate) fn set_up_for(component: &Redistributable) -> String {
    // Those that are left alone have the name that they give themselves: "Microsoft® DirectX® 9.0 Web setup".
    let name = component.name.replace(['®', '™'], "");
    let is_told = |word: &&str| !["Microsoft", "Web", "Setup", "setup", "Installer"].contains(word);
    let name: Vec<&str> = name.split_whitespace().filter(is_told).collect();
    let arch = match component.arch {
        Some(Arch::X86) => " (32-bit)",
        Some(Arch::X64) => " (64-bit)",
        Some(Arch::Arm64) => " (ARM)",
        None => "",
    };
    format!("Set-up for Microsoft {}{arch}", name.join(" "))
}

#[cfg(test)]
mod tests;
