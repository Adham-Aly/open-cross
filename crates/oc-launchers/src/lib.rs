//! Mac apps that open Windows programs: one small signed bundle per program.
//!
//! A bundle belongs to a program when the `launcher.toml` in it says so. Its name proves nothing, because people rename
//! their apps. Bundles are made out of sight and moved into place whole, so an interruption leaves the old one or the new one.

mod bundle;
mod place;
mod services;

pub use services::with_id;

use bundle::{Contents, Stub};
use oc_model::*;
use place::{Launcher, Work};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Names are chosen by looking at what is there, so only one call changes launchers at a time.
static CHANGING: Mutex<()> = Mutex::new(());

fn changing() -> MutexGuard<'static, ()> {
    CHANGING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the program's launcher, or brings the existing one up to date. Returns its path.
pub fn build(l: &Layout, b: &BottleFile, p: &ProgramEntry) -> Result<PathBuf> {
    let _changing = changing();
    let found = place::all(l)?.into_iter().filter(|f| f.file.program == p.id).collect();
    Ok(ensure(l, &Stub::load(l)?, b, p, found)?.path)
}

/// Where the launchers are at this moment, wherever people moved them within our folders. Does not wait for a repair.
pub fn paths(l: &Layout) -> Result<HashMap<ProgramId, PathBuf>> {
    let mut paths = HashMap::new();
    for launcher in place::all(l)? {
        paths.entry(launcher.file.program).or_insert(launcher.path);
    }
    Ok(paths)
}

/// Every launcher in our folders. Somebody may have made copies, so a program can have more than one.
pub fn all(l: &Layout) -> Result<Vec<(PathBuf, ProgramId)>> {
    let all = place::all(l)?.into_iter();
    Ok(all.map(|launcher| (launcher.path, launcher.file.program)).collect())
}

/// Deletes every launcher of the program that is still in our folders. Works when its bottle is gone already.
pub fn remove(l: &Layout, p: ProgramId) -> Result<()> {
    let _changing = changing();
    let work = Work::new(l, p)?;
    for launcher in place::all(l)?.into_iter().filter(|f| f.file.program == p) {
        work.discard(&launcher.path)?;
    }
    Ok(())
}

/// Mac apps of these programs that somebody has moved out of our folders. `find`: see `with_id`. Not those in the Trash.
pub fn moved_away(
    l: &Layout,
    programs: &[ProgramId],
    find: &dyn Fn(&str) -> Vec<PathBuf>,
) -> Vec<(PathBuf, ProgramId)> {
    let mut found = Vec::new();
    for p in programs {
        for path in find(&bundle::id_of(*p)) {
            let is_elsewhere = [&l.launchers, &l.support].iter().all(|ours| !path.starts_with(ours));
            let is_trash = path.iter().any(|name| name == ".Trash" || name == ".Trashes");
            let is_ours = |file: LauncherFile| file.program == *p && file.helper == l.helper();
            if is_elsewhere && !is_trash && bundle::owner(&path).is_some_and(is_ours) {
                found.push((path, *p));
            }
        }
    }
    found.sort();
    found
}

/// Deletes this one, which `all` or `moved_away` has found.
pub fn remove_one(l: &Layout, path: &Path, p: ProgramId) -> Result<()> {
    let _changing = changing();
    Work::new(l, p)?.discard(path)
}

/// Rebuilds missing or outdated launchers. Returns how many.
///
/// One that fails does not keep the others from being repaired; the first error is then returned.
pub fn repair_all(l: &Layout, bottles: &[BottleFile]) -> Result<u32> {
    let _changing = changing();
    if bottles.iter().all(|b| b.programs.is_empty()) {
        return Ok(0);
    }
    let stub = Stub::load(l)?;
    let mut found: HashMap<ProgramId, Vec<Launcher>> = HashMap::new();
    for launcher in place::all(l)? {
        found.entry(launcher.file.program).or_default().push(launcher);
    }
    let (mut repaired, mut failure) = (0, None);
    for (b, p) in bottles.iter().flat_map(|b| b.programs.iter().map(move |p| (b, p))) {
        match ensure(l, &stub, b, p, found.remove(&p.id).unwrap_or_default()) {
            Ok(done) => repaired += u32::from(done.changed),
            Err(e) => {
                tracing::warn!(program = %p.id, "launcher not repaired: {e}");
                failure.get_or_insert(e);
            }
        }
    }
    failure.map_or(Ok(repaired), Err)
}

struct Done {
    path: PathBuf,
    changed: bool,
}

/// Brings all launchers of one program in order: `found` are the existing ones, wherever they lie.
fn ensure(l: &Layout, stub: &Stub, b: &BottleFile, p: &ProgramEntry, found: Vec<Launcher>) -> Result<Done> {
    let work = Work::new(l, p.id)?;
    let contents = Contents::new(l, stub, b, p, &work)?;
    let folder = if p.shown {
        l.launchers.clone()
    } else {
        l.hidden_launchers(b.id)
    };
    let (here, elsewhere): (Vec<_>, Vec<_>) = found.into_iter().partition(|f| f.path.starts_with(&folder));

    let mut done: Option<Done> = None;
    for launcher in here {
        let refreshed = refresh(launcher.path, &contents, &work)?;
        match &mut done {
            Some(first) => first.changed |= refreshed.changed,
            None => done = Some(refreshed),
        }
    }
    let mut done = match done {
        Some(done) => done,
        None => {
            place::create_folder(&folder)?;
            let new = work.make(&contents, &folder)?;
            let path = place::move_to_free_name(&new, &folder, &contents.file_name())?;
            services::register(&path);
            Done { path, changed: true }
        }
    };
    // It was hidden or shown since. The new one is in place, so the old one can go.
    for launcher in elsewhere {
        work.discard(&launcher.path)?;
        done.changed = true;
    }
    Ok(done)
}

/// Updates one launcher where it lies.
fn refresh(mut path: PathBuf, contents: &Contents, work: &Work) -> Result<Done> {
    if contents.are_in(&path) {
        return Ok(Done { path, changed: false });
    }
    // The name first: were it last, an interruption would leave a new bundle with an old name, which looks like the user's choice.
    if let Some(folder) = path.parent().map(Path::to_path_buf)
        && place::follows_program(&path, contents)
    {
        services::forget(&path);
        path = place::move_to_free_name(&path, &folder, &contents.file_name())?;
    }
    work.replace(&path, contents)?;
    services::register(&path);
    Ok(Done { path, changed: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oc_testkit::{bottle, program};
    use std::fs;

    /// Between the search and the change, a person may put another app where the launcher was.
    #[test]
    fn what_took_the_place_of_a_launcher_is_neither_replaced_nor_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let l = Layout::inside(&dir.path().canonicalize().unwrap());
        fs::create_dir_all(l.stub().parent().unwrap()).unwrap();
        fs::write(l.stub(), fs::read("/usr/bin/true").unwrap()).unwrap();
        let (b, p) = &(bottle("A"), program("A", r"C:\x.exe"));
        let theirs = l.launchers.join("A.app");
        fs::create_dir_all(&theirs).unwrap();
        fs::write(theirs.join("mine.txt"), "mine").unwrap();

        let stub = Stub::load(&l).unwrap();
        let work = Work::new(&l, p.id).unwrap();
        let contents = Contents::new(&l, &stub, b, p, &work).unwrap();
        assert!(work.replace(&theirs, &contents).is_err());
        assert!(work.discard(&theirs).is_err());
        drop(work);
        assert_eq!(fs::read_to_string(theirs.join("mine.txt")).unwrap(), "mine");
        assert_eq!(fs::read_dir(&theirs).unwrap().count(), 1);
        // One that is gone already is as good as deleted.
        Work::new(&l, p.id)
            .unwrap()
            .discard(&l.launchers.join("B.app"))
            .unwrap();
    }
}
