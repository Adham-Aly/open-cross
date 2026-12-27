//! The text of `rules.txt`, which every process of a bottle reads as it starts.

use crate::{Release, visual_cpp};
use compatdb_core::{Argument, D3d8, D3d9, DllOverride, Dxgi, Exe, FieldError, OpenGl, Rule, Setting, Table};
use oc_model::*;
use std::collections::BTreeSet;

/// Fast arithmetic for old programs: 53 bits instead of 64. The engine sets it to 1 for everybody; an empty value removes it.
const REDUCED_PRECISION: &str = "FEX_X87REDUCEDPRECISION";
/// Many OpenGL games write `#extension` after the first lines of a shader. Windows drivers accept it, and so does the
/// engine's OpenGL with this. Without it their pictures lack whatever these shaders draw.
const LENIENT_SHADERS: &str = "allow_glsl_extension_directive_midshader";
/// How the engine notices that a program changes code it has run.
const CODE_CHECKS: &str = "FEX_SMCCHECKS";
/// What the emulator may use of the processor. By itself it does without [`AFP`] in 64-bit programs.
const PROCESSOR: &str = "FEX_HOSTFEATURES";
/// It does not check whether the processor has it.
const AFP: &str = "enableafp";
/// Draws Steam's windows.
const STEAM_WEB: &str = "steamwebhelper.exe";

/// May the user set this variable for a program? The rest belongs to the engine, to macOS or to us.
pub fn env_name_allowed(name: &str) -> bool {
    const PREFIXES: [&str; 5] = ["WINE", "FEX_", "DYLD_", "MTL_", "OPENCROSS_"];
    const NAMES: [&str; 6] = ["HOME", "PATH", "TMPDIR", "USER", "LOGNAME", "CFFIXED_USER_HOME"];
    let upper = name.to_ascii_uppercase();
    !PREFIXES.iter().any(|p| upper.starts_with(p))
        && !NAMES.contains(&upper.as_str())
        && !upper.contains(char::is_control)
        && compatdb_core::check_env_name(name).is_ok()
}

/// What the files of a program at a Windows path say about it, and what this Mac has.
pub(crate) trait Evidence {
    /// See [`oc_proc::mac::has_afp`].
    fn has_afp(&self) -> bool;
    /// Does it count with more digits than the engine's fast arithmetic has?
    fn needs_exact(&self, path: &str) -> bool;
    /// Is it a game of RPG Maker VX Ace?
    fn uses_rgss3(&self, target: &Target) -> bool;
    /// Does the bottle have all of Microsoft's Visual C++ runtime, and nothing that cannot work with it?
    fn wants_microsofts_runtime(&self) -> bool;
}

/// Where the person left the choice to us, the program's own files decide.
pub(crate) fn text(bottle: &BottleFile, release: &Release, evidence: &impl Evidence) -> Result<String> {
    let mut groups = by_exe(bottle)?;
    let mut table = Table::new();
    // Before the look into the files: what a program needs does not hold for the game it may start.
    let mut all = everybody(bottle, release, &groups).map_err(refused)?;
    if release.afp && evidence.has_afp() {
        all.set_env(PROCESSOR, AFP).map_err(refused)?;
    }
    if !release.visual_cpp && evidence.wants_microsofts_runtime() {
        all = all.with_dll_override(DllOverride::new(visual_cpp::PREFERRED).map_err(refused)?);
    }
    table.push(all);
    for group in &mut groups {
        let Some(path) = group.path else { continue };
        // For a game speed counts more.
        if group.settings.maths == Maths::Automatic && !group.game && evidence.needs_exact(path) {
            group.settings.maths = Maths::Exact;
        }
    }
    if bottle.kind == BottleKind::Steam && !release.steam_web.is_empty() {
        let mut rule = Rule::new(Exe::new(STEAM_WEB).map_err(refused)?);
        for argument in &release.steam_web {
            rule = rule.with_argument(Argument::new(argument).map_err(refused)?);
        }
        table.push(rule);
    }
    for group in groups {
        // Said again by name, because the engine's own rules for a program count more than ours for everybody.
        let mut rule = with(Rule::new(group.exe), release, &group.settings).map_err(refused)?;
        // Nearly all of them are called `Game.exe`, so another game of that name in the same bottle gets it too, and so does what
        // it starts.
        if !release.rgss3.is_empty() && group.targets.iter().any(|t| evidence.uses_rgss3(t)) {
            rule.set_env(CODE_CHECKS, &release.rgss3).map_err(refused)?;
        }
        if !rule.sets_nothing() {
            table.push(rule);
        }
    }
    let text = table.to_string();
    let read = Table::parse_strict(&text).map_err(|e| OcError::new(Code::Internal, format!("rules: {e}")))?;
    if read != table {
        return Err(OcError::new(Code::Internal, "the rules read back differently"));
    }
    Ok(text)
}

/// For work without a bottle: also no display. Else Wine's "please wait" window would take the focus during the setup.
pub(crate) fn template_text(release: &Release) -> Result<String> {
    let rule = || {
        let rule = Rule::new(Exe::Any).with_dll_override(DllOverride::new("winemac.drv=")?);
        with_web_pages(rule)
    };
    let mut table = Table::new();
    table.push(rule().map_err(refused)?);
    if release.hides_mono {
        // Its own rules keep Windows' setup from registering Wine Mono.
        let mono = || Ok(Rule::new(Exe::new("rundll32.exe")?).with_dll_override(DllOverride::new("mscoree=default")?));
        table.push(mono().map_err(refused)?);
    }
    Ok(table.to_string())
}

fn with_web_pages(rule: Rule) -> Result<Rule, FieldError> {
    Ok(rule.with_dll_override(DllOverride::new("mshtml=default")?))
}

fn everybody(bottle: &BottleFile, release: &Release, groups: &[Group<'_>]) -> Result<Rule, FieldError> {
    let mut rule = with_web_pages(Rule::new(Exe::Any))?;
    let mut settings = ProgramSettings::default();
    // Steam's games come and go without us, and they are told apart by an ID that whatever they start inherits.
    if bottle.kind == BottleKind::Program {
        // A program often only starts another one: a launcher its game, or the small `.exe` in front of every Unreal game
        // the real one. So what is set for the only program of a bottle holds for all that runs in it.
        let mut shown = groups.iter().filter(|g| g.shown);
        if let (Some(only), None) = (shown.next(), shown.next()) {
            settings = only.settings.clone();
        }
        rule = with_added(rule, bottle);
    }
    rule.set_env(LENIENT_SHADERS, "true")?;
    if bottle.high_resolution {
        // The engine calls every program aware of scaling. Those that are not would be tiny now, unless Wine scales them.
        rule = rule.with_dpi_aware(Setting::Reset);
    }
    with(rule, release, &settings)
}

/// DLLs that were added to a program count more than the engine's own of the same name. Where there is no added one, that is
/// the engine's still. For everybody, because a launcher may start the game that needs them.
fn with_added(mut rule: Rule, bottle: &BottleFile) -> Rule {
    let added: BTreeSet<&str> = bottle.programs.iter().flat_map(|p| bottle.added_dlls(p.id)).collect();
    for dll in added {
        let name = dll.strip_suffix(".dll").unwrap_or(dll);
        match DllOverride::new(format!("{name}=n,b")) {
            Ok(native) => rule = rule.with_dll_override(native),
            Err(e) => tracing::warn!("no rule can name the added {dll}: {e}"),
        }
    }
    rule
}

/// What the entries that start the same `.exe` ask for together. The engine knows nothing but this name of a program.
struct Group<'a> {
    exe: Exe,
    path: Option<&'a str>,
    targets: Vec<&'a Target>,
    game: bool,
    shown: bool,
    settings: ProgramSettings,
}

fn by_exe(bottle: &BottleFile) -> Result<Vec<Group<'_>>> {
    let mut groups: Vec<Group<'_>> = Vec::new();
    // Those that are shown come last, because the last one decides.
    let (shown, hidden): (Vec<_>, Vec<_>) = bottle.programs.iter().partition(|p| p.shown);
    for program in hidden.into_iter().chain(shown) {
        let exe = exe(program)?;
        let at = groups
            .iter()
            .position(|g| g.exe.as_str().eq_ignore_ascii_case(exe.as_str()));
        let at = at.unwrap_or_else(|| {
            groups.push(Group {
                exe,
                path: None,
                targets: Vec::new(),
                game: false,
                shown: false,
                settings: ProgramSettings::default(),
            });
            groups.len() - 1
        });
        let group = &mut groups[at];
        group.shown |= program.shown;
        group.targets.push(&program.target);
        group.path = match &program.target {
            Target::Windows { path } => Some(path),
            Target::SteamGame { .. } => None,
        };
        group.game = program.class == ProgramClass::Game;
        add(&mut group.settings, program);
    }
    Ok(groups)
}

/// A choice counts more than an automatic value.
fn add(all: &mut ProgramSettings, program: &ProgramEntry) {
    let s = &program.settings;
    if s.graphics != Graphics::Automatic {
        all.graphics = s.graphics;
    }
    if s.maths != Maths::Automatic {
        all.maths = s.maths;
    }
    all.hide_direct3d12 |= s.hide_direct3d12;
    all.apple_opengl |= s.apple_opengl;
    all.old_program_mode |= s.old_program_mode;
    all.performance_overlay |= s.performance_overlay;
    all.env
        .extend(s.env.iter().map(|(name, value)| (name.clone(), value.clone())));
}

fn exe(program: &ProgramEntry) -> Result<Exe> {
    if let Some(name) = program.settings.env.keys().find(|name| !env_name_allowed(name)) {
        return Err(OcError::new(
            Code::BadData,
            format!("the variable {name} may not be set"),
        ));
    }
    let name = match &program.target {
        Target::Windows { path } => match path.rsplit(['\\', '/']).next().unwrap_or_default() {
            // These would name other processes than this one.
            name if name == Exe::ANY || name.contains(':') => {
                return Err(OcError::new(Code::BadData, format!("{path} does not name a program")));
            }
            name => name.to_owned(),
        },
        Target::SteamGame { app_id } => format!("steam:{app_id}"),
    };
    Exe::new(name).map_err(refused)
}

fn with(mut rule: Rule, release: &Release, s: &ProgramSettings) -> Result<Rule, FieldError> {
    let graphics = match s.graphics {
        // Chosen with another engine. This one goes by its own rules.
        Graphics::Alternative if !release.mullion => Graphics::Automatic,
        graphics => graphics,
    };
    match graphics {
        Graphics::Automatic => {}
        Graphics::Compatible => {
            rule = rule.with_dxgi(Dxgi::Wined3d).with_d3d9(D3d9::Wined3d);
            if release.d3d8 {
                rule = rule.with_d3d8(D3d8::Wined3d);
            }
        }
        Graphics::Alternative => rule = rule.with_dxgi(Dxgi::Mullion),
    }
    // Without its core `d3d12.dll` is there and has no device for anybody, as on a PC with an old graphics card. Programs are
    // made for that; many end when the DLL itself is missing.
    let off = match (graphics, s.hide_direct3d12) {
        // The others would come from the usual Direct3D, which is not in use.
        (Graphics::Compatible, _) => Some("d3d12core,nvapi64,nvngx="),
        (Graphics::Automatic, true) => Some("d3d12core="),
        // Here one cannot be loaded without the other.
        (Graphics::Alternative, true) => Some("d3d12,d3d12core="),
        (_, false) => None,
    };
    if let Some(off) = off {
        rule = rule.with_dll_override(DllOverride::new(off)?);
    }
    if s.apple_opengl {
        rule = rule.with_opengl(OpenGl::Cgl);
    }
    if s.old_program_mode {
        rule = rule.with_force_nx(false);
    }
    if s.performance_overlay {
        rule = rule.with_metal_hud(true);
    }
    match s.maths {
        Maths::Automatic => {}
        Maths::Fast => rule.set_env(REDUCED_PRECISION, "1")?,
        Maths::Exact => rule.set_env(REDUCED_PRECISION, "")?,
    }
    for (name, value) in &s.env {
        rule.set_env(name, value)?;
    }
    Ok(rule)
}

fn refused(e: FieldError) -> OcError {
    OcError::new(Code::BadData, format!("rules: {e}")).caused_by(e)
}

#[cfg(test)]
mod tests;
