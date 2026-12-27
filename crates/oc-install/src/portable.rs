//! Programs without an installer: moving their files into a tree, and finding out later that one was an installer after all.

use crate::{
    additions::{self, Placement},
    command, conclude,
    context::{Context, now},
    discovery::{self, Found, Place},
    fault,
    folders::{self, PROGRAMS, files_below},
    merge::{Changes, Known, Link},
    naming,
    prepare::windows_path,
    transaction,
};
use oc_archive::Choice;
use oc_bottles::safe_fs::{self, Kind};
use oc_engine::paths::to_mac;
use oc_model::*;
use std::{collections::BTreeMap, path::Path, time::Duration};

/// The portable program of the bottle that this is another version of, and its folder below `C:\Programs`.
pub(crate) fn older_copy(programs: &[ProgramEntry], start: &Path, title: &str) -> Option<(ProgramId, String)> {
    let file = start.file_name()?.to_str()?;
    let portable = programs.iter().filter_map(|p| {
        let (folder, inside) = below_programs(p)?.split_once('\\')?;
        Some((p, folder, inside))
    });
    let mut fitting = portable.filter(|(p, folder, inside)| {
        naming::same_product(&p.name, title)
            || naming::same_text(folder, &windows_name(title))
            || naming::same_text(folder, &folder_name(title, start))
            || naming::same_text(naming::file_of(inside), file)
    });
    let (p, folder, _) = fitting.find(|(p, ..)| p.shown)?;
    Some((p.id, folder.to_owned()))
}

/// Where a portable program starts, below `C:\Programs\`. None for all others.
fn below_programs(p: &ProgramEntry) -> Option<&str> {
    let Target::Windows { path } = &p.target else {
        return None;
    };
    let (start, rest) = path.split_at_checked(PROGRAMS.len())?;
    rest.strip_prefix('\\').filter(|_| naming::same_text(start, PROGRAMS))
}

/// Windows paths of a program that was moved into a tree.
pub(crate) struct Placed {
    pub start: String,
    /// Empty: its own folder.
    pub work_dir: String,
    /// What is still to be put into the folder of the older copy.
    pub files: Vec<Placement>,
}

/// Moves the folder `staged` into the tree as `C:\Programs\<name>`, without a folder that only wraps everything: that one
/// often bears the version. Where an older copy lies nothing is moved: which of its files stay is for `additions` to say.
/// `start` and `work_dir` are below `staged`; without a
/// `work_dir` it is the program's own folder.
pub(crate) fn place(tree: &Path, staged: &Path, start: &Path, work_dir: Option<&Path>, name: &str) -> Result<Placed> {
    let (mut staged, mut start, mut work_dir) = (staged.to_owned(), start, work_dir);
    if let [(only, Kind::Folder)] = safe_fs::list(&staged)?.as_slice()
        && let Ok(inside) = start.strip_prefix(only)
    {
        (staged, start) = (staged.join(only), inside);
        // Outside of what is kept, it names nothing.
        work_dir = work_dir.and_then(|w| w.strip_prefix(only).ok());
    }
    let parent = folders::drive_c(tree).join(naming::file_of(PROGRAMS));
    let folder = parent.join(name);
    let mut placed = Placed {
        start: format!("{PROGRAMS}\\{name}\\{}", windows_path(start)?),
        work_dir: match work_dir.filter(|w| Some(*w) != start.parent()) {
            Some(folder) => {
                let folder = format!("{PROGRAMS}\\{name}\\{}", windows_path(folder)?);
                folder.trim_end_matches('\\').to_owned()
            }
            None => String::new(),
        },
        files: Vec::new(),
    };
    fault::point()?;
    safe_fs::create_dir_all(&parent)?;
    if safe_fs::metadata(&folder)?.is_none() {
        for file in files_below(&staged, usize::MAX, usize::MAX)? {
            additions::not_newer_than_now(&staged.join(file))?;
        }
        safe_fs::rename(&staged, &folder)?;
        return Ok(placed);
    }
    let folder = Path::new(naming::file_of(PROGRAMS)).join(name);
    let files = files_below(&staged, usize::MAX, usize::MAX)?;
    placed.files = files
        .into_iter()
        .map(|file| Placement {
            from: staged.join(&file),
            to: folder.join(file),
        })
        .collect();
    Ok(placed)
}

/// The names of other programs for people in the folder of `program`. Asked before it is placed, where older versions may lie.
pub(crate) fn further(program: &Path) -> Vec<String> {
    let found = oc_archive::further_programs(program).unwrap_or_else(|e| {
        tracing::warn!("other programs beside {} are unknown: {e}", program.display());
        Vec::new()
    });
    let names = found.iter().filter_map(|f| f.file_name()?.to_str());
    // Windows has no way to write some.
    names
        .filter(|n| windows_path(Path::new(n)).is_ok())
        .map(str::to_owned)
        .collect()
}

/// The Windows path of `file` in the folder of `program`, which is one too.
pub(crate) fn beside(program: &str, file: &str) -> String {
    format!("{}\\{file}", naming::folder_of(program))
}

/// How the program that a newer copy replaces was started without the person's doing, when a note of its makers says so.
pub(crate) fn noted(l: &Layout, b: &BottleFile, replaced: Option<ProgramId>) -> Option<Link> {
    let p = b.programs.iter().find(|p| Some(p.id) == replaced)?;
    let Target::Windows { path } = &p.target else {
        return None;
    };
    let (folder, _) = below_programs(p)?.split_once('\\')?;
    let folder = to_mac(b, l, b.live_tree, &format!("{PROGRAMS}\\{folder}"))?;
    let start = oc_archive::noted_start(&folder, &to_mac(b, l, b.live_tree, path)?)?;
    Some(Link {
        // The note does not name it.
        name: String::new(),
        target: path.clone(),
        args: command::split(&start.arguments),
    })
}

/// The folder below `C:\Programs` for a new program. Old programs that do not know Unicode cannot open files below a folder
/// with other letters than theirs, so it only has those that all of them know.
pub(crate) fn folder_name(title: &str, start: &Path) -> String {
    let file = start.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    [title, file]
        .into_iter()
        .find(|name| name.is_ascii())
        .map_or_else(|| "Program".into(), windows_name)
}

/// [`folder_name`], with a number when another program has a folder of that name.
pub(crate) fn free_folder(tree: &Path, title: &str, start: &Path) -> String {
    let programs = folders::drive_c(tree).join(naming::file_of(PROGRAMS));
    let name = folder_name(title, start);
    let mut free = name.clone();
    for number in 2.. {
        if !safe_fs::exists(&programs.join(&free)) {
            break;
        }
        free = format!("{name} {number}");
    }
    free
}

/// A name that Windows accepts too.
fn windows_name(title: &str) -> String {
    let name: String = safe_name(title)
        .chars()
        .map(|c| if r#"<>"\|?*"#.contains(c) { '-' } else { c })
        .collect();
    let name = name.trim_end_matches(['.', ' ']);
    let device = naming::stem(name).to_uppercase();
    let is_device = ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str())
        || (device.len() == 4 && (device.starts_with("COM") || device.starts_with("LPT")));
    if name.is_empty() || is_device {
        format!("Program {name}").trim_end().to_owned()
    } else {
        name.to_owned()
    }
}

/// Portable programs whose file this tree does not have: as they are in it, when their folder says so.
pub(crate) fn earlier_copies(place: &Place<'_>, gone: &[&ProgramEntry]) -> Vec<Found> {
    let find = |p: &&ProgramEntry| {
        let (folder, _) = below_programs(p)?.split_once('\\')?;
        let programs = folders::drive_c(&place.root()).join(naming::file_of(PROGRAMS));
        let Choice::One(file) = discovery::choose(&programs.join(folder), &p.name) else {
            return None;
        };
        let found = place.program_at(&file)?;
        Some(Found {
            name: p.name.clone(),
            ..found
        })
    };
    gone.iter().filter_map(find).collect()
}

/// What appeared in the live tree by itself and is not among the bottle's programs. A program that only makes shortcuts to
/// itself has installed nothing.
pub(crate) fn installed_later(cx: &Context<'_>, b: &BottleFile) -> Changes {
    let place = Place::new(cx, b, b.live_tree, None, &b.name);
    let mut found = place.announced();
    found.retain(|f| {
        let is_known =
            |p: &ProgramEntry| matches!(&p.target, Target::Windows { path } if naming::same_text(path, &f.target));
        !b.programs.iter().any(is_known)
    });
    let known = Known {
        programs: &b.programs,
        is_there: &|_| true,
        links: Vec::new(),
        replaced: None,
    };
    Changes::new(&known, &found).0
}

pub(crate) fn adopt(cx: &Context<'_>, id: BottleId) -> Result<Vec<ProgramId>> {
    let _lock = cx.store.lock_exclusive(id, Duration::ZERO)?;
    let b = cx.store.load(id)?;
    cx.require_fitting(&b)?;
    cx.stop(&cx.layout.tree(id, b.live_tree))?;
    let mut changes = installed_later(cx, &b);
    if changes.added.is_empty() {
        return Ok(Vec::new());
    }
    let is_portable = |p: &ProgramEntry| below_programs(p).is_some();
    // The installed program takes the place of the file that installed it.
    let shown = b.programs.iter().filter(|p| p.shown);
    if shown.clone().count() == shown.filter(|p| is_portable(p)).count() {
        changes.added[0].shown = true;
    }
    let hides = changes.added[0].shown;
    fault::point()?;
    let b = cx.store.update(id, &mut |b| {
        changes.apply(b);
        for p in b.programs.iter_mut().filter(|p| hides && is_portable(p)) {
            p.shown = false;
        }
        Ok(())
    })?;
    let noted = changes.added.iter().try_for_each(|p| note_receipt(cx, &b, p));
    transaction::logged("noting when the programs came", noted);
    // From here on everything can be made up for at the next start.
    let done = cx.write_rules(&b).and_then(|()| {
        conclude::present(
            cx,
            &b,
            &b.programs.iter().map(|p| p.id).collect::<Vec<_>>(),
            &BTreeMap::new(),
        )
    });
    transaction::logged("showing the programs that were found", done);
    Ok(changes.touched())
}

/// For a program that came by itself. What was saved in its folder is known by its receipt; without one everything there counts.
fn note_receipt(cx: &Context<'_>, b: &BottleFile, p: &ProgramEntry) -> Result<()> {
    let Target::Windows { path } = &p.target else {
        return Ok(());
    };
    let tree = cx.layout.tree(b.id, b.live_tree);
    let since = |file: std::path::PathBuf| {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(file).ok()?.ctime().try_into().ok()
    };
    // Somebody may have used it before we found it.
    let came = discovery::linked_at(&tree, path).or_else(|| since(to_mac(b, &cx.layout, b.live_tree, path)?));
    let came = came.unwrap_or(u64::MAX).min(now());
    // An undo looks for the last install of ours. This was none, and what was saved since then is not to be lost by it.
    let ready = match cx.store.installed_at(b)? {
        0 => came,
        ready => ready,
    };
    let receipt = Receipt {
        schema: 1,
        program: p.id,
        installed: came,
        ready,
        first_ready: came,
        source_name: p.name.clone(),
        source_sha256: String::new(),
        family: None,
        silent: false,
        // One without this is a program that is its own file.
        exit_code: Some(0),
        tree: b.installs_of(b.live_tree),
        engine: b.engine.clone(),
        uninstall_command: String::new(),
    };
    cx.store.save_receipt(b.id, &receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names() {
        for (title, name) in [
            ("PuTTY", "PuTTY"),
            ("What? Why*", "What- Why-"),
            ("Dots...", "Dots"),
            ("con", "Program con"),
            ("COM1.old", "Program COM1.old"),
            ("???", "---"),
            ("..", "Program"),
            ("a/b:c\\d", "a-b-c-d"),
        ] {
            assert_eq!(folder_name(title, Path::new("x.exe")), name, "{title}");
        }
        let named = |title, start| folder_name(title, Path::new(start));
        assert_eq!(named("洞窟物語", "dou/Doukutsu.exe"), "Doukutsu");
        assert_eq!(named("Größe", "größe.exe"), "Program");
    }

    #[test]
    fn placing() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("tree/drive_c/x", "");
        write("one/bin/app.exe", "1");
        write("one/old.dll", "1");
        let place = |staged: &str| {
            let (staged, start) = (root.join(staged), Path::new("bin/app.exe"));
            place(&root.join("tree"), &staged, start, None, "App-").unwrap()
        };
        let first = place("one");
        assert_eq!(
            (first.start.as_str(), first.files.len()),
            (r"C:\Programs\App-\bin\app.exe", 0)
        );
        assert!(!root.join("one").exists());

        // Over an older copy it only says what goes where.
        write("two/App 2/bin/app.exe", "2");
        let (staged, start) = (root.join("two"), Path::new("App 2/bin/app.exe"));
        let second = super::place(&root.join("tree"), &staged, start, None, "App-").unwrap();
        assert_eq!(second.start, first.start);
        assert_eq!(
            second.files,
            [Placement {
                from: root.join("two/App 2/bin/app.exe"),
                to: "Programs/App-/bin/app.exe".into()
            }]
        );
        assert_eq!(
            std::fs::read_to_string(root.join("tree/drive_c/Programs/App-/bin/app.exe")).unwrap(),
            "1"
        );
    }
}
