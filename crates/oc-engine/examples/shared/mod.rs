//! What the examples on the real engine share: a home with our helper, and bottles in it.

use oc_engine::Mach9;
use oc_model::*;
use std::{fs, path::Path, process::Command, time::Duration};

pub fn layout(home: &Path) -> Layout {
    fs::create_dir_all(home).unwrap();
    let layout = Layout::inside(&fs::canonicalize(home).unwrap());
    if !layout.helper().exists() {
        fs::create_dir_all(layout.helper().parent().unwrap()).unwrap();
        fs::copy(oc_testkit::built_program("opencross-helper").unwrap(), layout.helper()).unwrap();
    }
    layout
}

/// A bottle whose tree is a new copy of the template.
pub fn bottle(l: &Layout, engine: &Mach9, name: &str) -> BottleFile {
    let mut b = oc_testkit::bottle(name);
    b.engine = engine.id().clone();
    let tree = l.tree(b.id, 1);
    for folder in [
        tree.parent().unwrap(),
        &l.requests(b.id),
        &l.program_files(name).join("Documents"),
    ] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(l.rules(b.id), engine.rules_text(&b).unwrap()).unwrap();
    let copied = Command::new("/bin/cp")
        .arg("-cRp")
        .args([l.template(engine.id()), tree])
        .status()
        .unwrap();
    assert!(copied.success());
    b
}

pub fn command(engine: &Mach9, b: &BottleFile, args: &[&str]) -> RunOutput {
    let args: Vec<_> = args.iter().map(|&a| a.into()).collect();
    let plan = engine.plan_command(b, 1, &args, &[]).unwrap();
    engine.run(&plan, Some(Duration::from_secs(300))).unwrap()
}

pub fn stop(engine: &Mach9, tree: &Path) {
    engine.stop_and_confirm(tree, Duration::from_secs(20)).unwrap();
}
