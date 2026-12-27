//! Did an installer put a Windows driver into the tree?

use crate::folders;
use oc_bottles::safe_fs;
use oc_shell::{RegValue, Registry};
use std::{collections::BTreeSet, path::Path};

/// True when `tree` has a driver file or a driver service that `base` does not have. Nothing is started, so it does not
/// matter that drivers cannot run.
pub(crate) fn was_added(base: &Path, tree: &Path) -> bool {
    let is_new = |list: fn(&Path) -> BTreeSet<String>| !list(tree).is_subset(&list(base));
    is_new(files) || is_new(services)
}

fn files(tree: &Path) -> BTreeSet<String> {
    let folder = folders::drive_c(tree).join("windows/system32/drivers");
    let entries = safe_fs::list(&folder).unwrap_or_default().into_iter();
    entries
        .map(|(name, _)| name.to_lowercase())
        .filter(|name| name.ends_with(".sys"))
        .collect()
}

/// Services of the kinds that Windows loads into its kernel.
fn services(tree: &Path) -> BTreeSet<String> {
    const KERNEL: u32 = 1;
    const FILE_SYSTEM: u32 = 2;
    let registry = match Registry::open(tree, "system.reg") {
        Ok(registry) => registry,
        Err(e) => {
            tracing::warn!("cannot look for drivers: {e}");
            return BTreeSet::new();
        }
    };
    let name = |path: &str| {
        // `System\CurrentControlSet\Services\name`, or ControlSet001.
        let parts: Vec<&str> = path.split('\\').collect();
        match parts.as_slice() {
            [system, _, services, name]
                if system.eq_ignore_ascii_case("System") && services.eq_ignore_ascii_case("Services") =>
            {
                Some(name.to_lowercase())
            }
            _ => None,
        }
    };
    registry
        .keys()
        .filter(|key| matches!(key.value("Type"), Some(RegValue::Number(KERNEL | FILE_SYSTEM))))
        .filter_map(|key| name(&key.path))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(services: &[(&str, u32)], files: &[&str]) -> tempfile::TempDir {
        let folder = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let drivers = folder.path().join("drive_c/windows/system32/drivers");
        std::fs::create_dir_all(&drivers).unwrap();
        for file in files {
            std::fs::write(drivers.join(file), "").unwrap();
        }
        let mut text = String::from("WINE REGISTRY Version 2\n;; All keys relative to \\\\Machine\n\n");
        for (name, kind) in services {
            text += &format!("[System\\\\ControlSet001\\\\Services\\\\{name}] 1\n\"Type\"=dword:{kind:08x}\n\n");
        }
        std::fs::write(folder.path().join("system.reg"), text).unwrap();
        folder
    }

    #[test]
    fn drivers() {
        let base = tree(&[("winebth", 1), ("Spooler", 16)], &["mountmgr.sys"]);
        let is = |services, files| was_added(base.path(), tree(services, files).path());
        assert!(!is(
            &[("WineBth", 1), ("AppService", 16)],
            &["MountMgr.sys", "notes.txt"]
        ));
        assert!(is(&[("winebth", 1), ("fxdriver", 1)], &["mountmgr.sys"]));
        assert!(is(&[], &["fx.sys"]));
        assert!(!is(&[], &[]));
    }
}
