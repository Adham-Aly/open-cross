//! The engine's log lines about the rules that apply to a program. The rules are read by the engine's own code.

use compatdb_core::{Arch, Scalar, Table, VersionInfo};
use oc_testkit::{pe, tree};
use std::{env, fs, io::Read, path::Path};

/// Writes the lines for a program that starts, and returns the value of the rule `dxgi`, `default` without one.
pub fn log(image: &str, file: &Path) -> Result<String, String> {
    let mut head = Vec::new();
    let read = fs::File::open(file).and_then(|file| file.take(4096).read_to_end(&mut head));
    read.map_err(|e| format!("{}: {e}", file.display()))?;
    let (arch, arch_name) = match pe::arch_of(&head) {
        Some(oc_model::Arch::X86) => (Arch::I386, "i386"),
        Some(oc_model::Arch::X64) => (Arch::X86_64, "x86_64 (arm64ec)"),
        Some(oc_model::Arch::Arm64) | None => (Arch::Aarch64, "aarch64"),
    };
    let rules_file = env::var("WINE_COMPATDB_FILE").ok();
    let rules = rules_file
        .as_ref()
        .map(|file| fs::read_to_string(file).map_err(|e| format!("{file}: {e}")))
        .transpose()?;
    let (rules, faults) = Table::parse_file_lenient(rules.as_deref().unwrap_or_default());

    let name = tree::file_name(image).to_lowercase();
    let mut lines = vec![format!("{name} [{arch_name}]")];
    lines.extend(faults.iter().map(|fault| format!("  {fault}")));
    lines.extend(rules_file.map(|file| format!("  WINE_COMPATDB_FILE = {file}")));
    let version = VersionInfo {
        arch: Some(arch),
        ..VersionInfo::default()
    };
    let found = rules.with_builtin().resolve(&name, &version, steam_app());
    for (scalar, key) in [
        (Scalar::Dxgi, "dxgi"),
        (Scalar::D3d9, "d3d9"),
        (Scalar::D3d8, "d3d8"),
        (Scalar::MetalHud, "metal_hud"),
        (Scalar::ForceNx, "force_nx"),
        (Scalar::OpenGl, "opengl"),
    ] {
        let state = found.scalar(scalar);
        lines.push(match (&state.value, &state.set_by) {
            (Some(value), Some(origin)) => format!("  {key} = {}, {}", value.as_str(), origin.label()),
            _ => format!("  {key} = unset"),
        });
    }
    for (rule, origin) in found.dll_overrides.iter().zip(&found.dll_overrides_from) {
        lines.push(format!("  dll_overrides = {} ({})", rule.as_str(), origin.label()));
    }
    for step in found.env_steps(|name| env::var_os(name).is_some()) {
        let what = match &step.replaced_by {
            Some(later) => format!("replaced by a later entry from {}", later.label()),
            None if !step.applied => "left alone".into(),
            None => step.removes.map_or("set".into(), |earlier| {
                format!("removes the value from {}", earlier.label())
            }),
        };
        let (name, value) = (step.entry.name().as_str(), step.entry.value().unwrap_or_default());
        lines.push(format!("  env {name}={value}, {}: {what}", step.origin.label()));
    }
    let lines: Vec<_> = lines.iter().map(|line| format!("compatdb: {line}")).collect();
    crate::log(&lines.join("\n"));
    let dxgi = &found.scalar(Scalar::Dxgi).value;
    Ok(dxgi.as_ref().map_or("default", |value| value.as_str()).to_owned())
}

fn steam_app() -> Option<u32> {
    env::var("SteamAppId").ok()?.parse().ok()
}
