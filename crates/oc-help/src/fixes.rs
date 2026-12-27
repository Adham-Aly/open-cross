use crate::runtime;
use oc_model::{
    Arch, BottleFile, FixId, Graphics, Maths, PeInfo, ProgramClass, ProgramEntry, ProgramId, ProgramSettings,
    Remedy as Fix, Replaced, SetByFix,
};

/// What the conditions of the table look at.
pub(crate) struct Case<'a> {
    pub bottle: &'a BottleFile,
    pub program: &'a ProgramEntry,
    pub pe: &'a PeInfo,
    /// What did not help this program before and is not set any more.
    pub tried: &'a [FixId],
}

type Helps = fn(&Case<'_>) -> bool;

/// The order in which settings are tried, and when each can help. A step is left out once it was tried. It never replaces
/// a choice the user made in Advanced, so that undoing leads back to where the user was. 64-bit programs do not use the
/// arithmetic unit that exact arithmetic is about.
const SETTINGS: [(FixId, Helps); 6] = [
    (FixId::UseDirect3d11, |c| {
        c.direct3d12() && !c.settings().hide_direct3d12
    }),
    // Before the compatible ones: two big Unreal games had no menu after 50 s on those, and had it on these.
    (FixId::AlternativeGraphics, |c| {
        c.direct3d10_or_later() && c.may_choose_graphics()
    }),
    (FixId::CompatibleGraphics, |c| c.graphics() && c.may_choose_graphics()),
    (FixId::ExactMaths, |c| {
        c.pe.arch == Arch::X86 && c.settings().maths == Maths::Automatic
    }),
    (FixId::OldProgramMode, |c| {
        c.pe.arch == Arch::X86 && !c.settings().old_program_mode
    }),
    (FixId::StandardSync, |c| c.bottle.fast_sync),
];

/// Every fix that changes a setting.
pub fn setting_fixes() -> impl Iterator<Item = FixId> {
    SETTINGS.into_iter().map(|(id, _)| id)
}

impl Case<'_> {
    pub fn settings(&self) -> &ProgramSettings {
        &self.program.settings
    }
    fn game(&self) -> bool {
        self.program.class == ProgramClass::Game
    }
    fn imports(&self, starts: &[&str]) -> bool {
        self.pe
            .imports
            .iter()
            .any(|dll| starts.iter().any(|s| dll.starts_with(s)))
    }
    /// Games often load their graphics from an engine DLL, and .NET programs name only .NET: the imports cannot rule it out.
    fn unknown(&self) -> bool {
        self.game() || self.pe.dotnet
    }
    /// Has the person chosen none? What an earlier step has set is not a choice.
    fn may_choose_graphics(&self) -> bool {
        let set_by = match self.settings().graphics {
            Graphics::Automatic => return true,
            Graphics::Compatible => FixId::CompatibleGraphics,
            Graphics::Alternative => FixId::AlternativeGraphics,
        };
        self.program.fixes.contains(&set_by)
    }
    /// Does it draw with something that the engine has more than one of? OpenGL and DirectDraw have none.
    pub fn graphics(&self) -> bool {
        self.unknown() || self.direct3d10_or_later() || self.imports(&["d3d"])
    }
    /// The alternative graphics are only for these. What names an older one uses that.
    pub fn direct3d10_or_later(&self) -> bool {
        self.unknown() && !self.imports(&["d3d8.", "d3d9."])
            || self.direct3d12()
            || self.imports(&["d3d10", "d3d11", "d3dx10", "d3dx11", "dxgi.", "d2d1."])
    }
    /// Once it is hidden, the log no longer shows it.
    pub fn direct3d12(&self) -> bool {
        self.imports(&["d3d12"]) || self.was_tried(FixId::UseDirect3d11)
    }
    pub fn was_tried(&self, id: FixId) -> bool {
        self.program.fixes.contains(&id) || self.tried.contains(&id)
    }
}

/// `missing`: component IDs, first the one from `missing_dotnet`, then those from `missing_runtimes`, asked with a `have`
/// for which the engine's stand-ins do not count. `pe`: the program's own file; the caller adds `d3d12.dll` to its imports
/// when `uses_direct3d12` finds it in the log, because many programs load it only while they run, and takes it out when
/// `runs_without_direct3d12` says so. `tried`: what did not help before, beside the program's own `fixes`.
pub fn next_fix(b: &BottleFile, p: &ProgramEntry, pe: &PeInfo, missing: &[String], tried: &[FixId]) -> Option<Fix> {
    let component = missing
        .iter()
        .find(|id| !b.runtimes.contains_key(*id) && runtime(id).is_some());
    if let Some(id) = component {
        return Some(Fix {
            id: FixId::AddRuntime,
            runtime: Some(id.clone()),
        });
    }
    let case = Case {
        bottle: b,
        program: p,
        pe,
        tried,
    };
    SETTINGS
        .iter()
        .find(|(id, helps)| !case.was_tried(*id) && helps(&case))
        .map(|&(id, _)| Fix { id, runtime: None })
}

/// Puts back what the fixes before it have set, changes the settings and notes the fix as tried. So each one is tried alone,
/// and a step that did not help cannot spoil the next. For `AddRuntime` installing goes through `oc-install`, and an
/// installed component stays. `tried`: as for `next_fix`. Those are not set, so they are not noted as fixes of the program:
/// what looks like one of them now is a choice of the person.
pub fn apply(fix: &Fix, b: &mut BottleFile, p: ProgramId, tried: &[FixId]) {
    restore(b, p);
    let Some(program) = b.programs.iter_mut().find(|e| e.id == p) else {
        tracing::warn!("no program {p} to fix");
        return;
    };
    let (before, sync_before) = (program.settings.clone(), b.fast_sync);
    // It was tried because the program has Direct3D 12.
    let has_direct3d12 = program.fixes.iter().chain(tried).any(|id| *id == FixId::UseDirect3d11);
    set(fix.id, has_direct3d12, &mut program.settings, &mut b.fast_sync);
    program.set_by_fix = Some(difference((&before, sync_before), (&program.settings, b.fast_sync)));
    if !program.fixes.contains(&fix.id) {
        program.fixes.push(fix.id);
    }
}

fn set(id: FixId, has_direct3d12: bool, s: &mut ProgramSettings, fast_sync: &mut bool) {
    match id {
        FixId::AddRuntime => {}
        FixId::UseDirect3d11 => s.hide_direct3d12 = true,
        FixId::CompatibleGraphics => {
            // Not with Apple's OpenGL: it is too old for Direct3D 11, and games made with Unity end with an error on it.
            s.graphics = Graphics::Compatible;
            // It does not draw Direct3D 12. A program that has it would go on using it.
            s.hide_direct3d12 |= has_direct3d12;
        }
        FixId::AlternativeGraphics => s.graphics = Graphics::Alternative,
        FixId::ExactMaths => s.maths = Maths::Exact,
        FixId::OldProgramMode => s.old_program_mode = true,
        FixId::StandardSync => *fast_sync = false,
    }
}

fn difference(
    (before, sync_before): (&ProgramSettings, bool),
    (after, sync_after): (&ProgramSettings, bool),
) -> SetByFix {
    fn change<T: PartialEq + Copy>(before: T, after: T) -> Option<Replaced<T>> {
        (before != after).then_some(Replaced { before, after })
    }
    // Each by its name: whoever adds a setting has to say here whether fixes change it.
    let ProgramSettings {
        graphics,
        maths,
        hide_direct3d12,
        old_program_mode,
        apple_opengl: _,
        performance_overlay: _,
        env: _,
    } = before;
    SetByFix {
        graphics: change(*graphics, after.graphics),
        maths: change(*maths, after.maths),
        hide_direct3d12: change(*hide_direct3d12, after.hide_direct3d12),
        old_program_mode: change(*old_program_mode, after.old_program_mode),
        fast_sync: change(sync_before, sync_after),
    }
}

/// Puts back what the fixes have set, and forgets that they were tried.
pub fn undo_all(b: &mut BottleFile, p: ProgramId) {
    restore(b, p);
    let Some(program) = b.programs.iter_mut().find(|e| e.id == p) else {
        tracing::warn!("no program {p} to put back");
        return;
    };
    program.fixes.clear();
}

/// Puts back every setting that still has the value the last fix gave it. What the user has changed since then stays, and so do
/// installed components.
fn restore(b: &mut BottleFile, p: ProgramId) {
    let Some(program) = b.programs.iter_mut().find(|e| e.id == p) else {
        return;
    };
    let Some(set) = program.set_by_fix.take() else {
        return;
    };
    let s = &mut program.settings;
    take_back(&mut s.graphics, &set.graphics);
    take_back(&mut s.maths, &set.maths);
    take_back(&mut s.hide_direct3d12, &set.hide_direct3d12);
    take_back(&mut s.old_program_mode, &set.old_program_mode);
    // The programs of a bottle share it. While it helps another one it stays, and that one's fix puts it back in the end.
    match b.programs.iter_mut().find(|e| e.id != p && holds_sync(e)) {
        None => take_back(&mut b.fast_sync, &set.fast_sync),
        Some(other) => {
            if let (Some(theirs), Some(ours)) = (&mut other.set_by_fix, set.fast_sync) {
                theirs.fast_sync.get_or_insert(ours);
            }
        }
    }
}

fn take_back<T: PartialEq + Copy>(now: &mut T, set: &Option<Replaced<T>>) {
    if let Some(set) = set.as_ref().filter(|set| set.after == *now) {
        *now = set.before;
    }
}

/// Does this program need the setting that `StandardSync` changes?
fn holds_sync(p: &ProgramEntry) -> bool {
    p.set_by_fix.is_some() && p.fixes.last() == Some(&FixId::StandardSync)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use oc_model::{BottleId, BottleKind, EngineId, Target, VersionStrings};
    use proptest::prelude::*;

    pub(crate) fn pe(arch: Arch, imports: &[&str]) -> PeInfo {
        PeInfo {
            arch,
            gui: true,
            is_dll: false,
            dotnet: false,
            imports: imports.iter().map(|s| s.to_string()).collect(),
            delay_imports: Vec::new(),
            version: VersionStrings::default(),
            wants_admin: false,
        }
    }
    pub(crate) fn program(class: ProgramClass, arch: Arch) -> ProgramEntry {
        ProgramEntry {
            id: ProgramId::new(),
            name: "Test".into(),
            target: Target::Windows {
                path: r"C:\Test\test.exe".into(),
            },
            args: vec![],
            work_dir: String::new(),
            arch,
            class,
            shown: true,
            settings: ProgramSettings::default(),
            fixes: vec![],
            fixed_by_itself: false,
            set_by_fix: None,
        }
    }
    pub(crate) fn bottle(programs: Vec<ProgramEntry>) -> BottleFile {
        BottleFile {
            schema: 1,
            id: BottleId::new(),
            name: "Test".into(),
            kind: BottleKind::Program,
            engine: EngineId("mach9-test".into()),
            live_tree: 1,
            previous_tree: None,
            files_folder: "Test".into(),
            high_resolution: false,
            fast_sync: true,
            language: String::new(),
            runtimes: Default::default(),
            folders: vec![],
            programs,
            additions: Vec::new(),
            moved: Vec::new(),
            failed_move: None,
        }
    }

    fn apply(fix: &Fix, b: &mut BottleFile, p: ProgramId) {
        super::apply(fix, b, p, &[]);
    }
    fn next_fix(b: &BottleFile, p: &ProgramEntry, pe: &PeInfo, missing: &[String]) -> Option<Fix> {
        super::next_fix(b, p, pe, missing, &[])
    }

    /// Presses Try a Fix until nothing is left.
    fn all_steps(b: &mut BottleFile, pe: &PeInfo, missing: &[&str]) -> Vec<String> {
        let missing: Vec<String> = missing.iter().map(|s| s.to_string()).collect();
        let mut steps = vec![];
        while let Some(fix) = next_fix(b, &b.programs[0], pe, &missing) {
            assert!(steps.len() < 20, "does not end: {steps:?}");
            let id = b.programs[0].id;
            apply(&fix, b, id);
            match &fix.runtime {
                Some(id) => {
                    b.runtimes.insert(id.clone(), b.live_tree);
                    steps.push(id.clone());
                }
                None => steps.push(fix.id.to_string()),
            }
        }
        steps
    }

    #[test]
    fn steps_come_in_order_and_only_when_they_can_help() {
        use Arch::*;
        use ProgramClass::*;
        const D11: &str = "use-direct3d11";
        const COMPATIBLE: &str = "compatible-graphics";
        const OTHER: &str = "alternative-graphics";
        const EXACT: &str = "exact-maths";
        const OLD: &str = "old-program-mode";
        const SYNC: &str = "standard-sync";
        type Row = (
            ProgramClass,
            Arch,
            &'static [&'static str],
            &'static [&'static str],
            &'static [&'static str],
        );
        let rows: [Row; 13] = [
            (App, X64, &["kernel32.dll"], &[], &[SYNC]),
            (App, X86, &["kernel32.dll"], &[], &[EXACT, OLD, SYNC]),
            (App, Arm64, &["user32.dll"], &[], &[SYNC]),
            (Console, X86, &[], &["vc2010"], &["vc2010", EXACT, OLD, SYNC]),
            (App, X64, &["opengl32.dll"], &[], &[SYNC]),
            (App, X86, &["ddraw.dll"], &[], &[EXACT, OLD, SYNC]),
            (App, X86, &["d3d9.dll"], &[], &[COMPATIBLE, EXACT, OLD, SYNC]),
            (App, X64, &["d3d11.dll", "dxgi.dll"], &[], &[OTHER, COMPATIBLE, SYNC]),
            (App, X64, &["d2d1.dll"], &[], &[OTHER, COMPATIBLE, SYNC]),
            (App, X64, &["d3d12.dll"], &[], &[D11, OTHER, COMPATIBLE, SYNC]),
            (Game, X64, &["unityplayer.dll"], &[], &[OTHER, COMPATIBLE, SYNC]),
            (
                Game,
                X86,
                &["d3d9.dll"],
                &["directx"],
                &["directx", COMPATIBLE, EXACT, OLD, SYNC],
            ),
            (
                Game,
                X64,
                &["d3d12.dll"],
                &["vc2022", "directx"],
                &["vc2022", "directx", D11, OTHER, COMPATIBLE, SYNC],
            ),
        ];
        for (class, arch, imports, missing, expected) in rows {
            let mut b = bottle(vec![program(class, arch)]);
            assert_eq!(
                all_steps(&mut b, &pe(arch, imports), missing),
                expected,
                "{class:?} {arch:?} {imports:?}"
            );
        }
    }

    #[test]
    fn dotnet_programs_may_use_any_graphics() {
        let mut dotnet = pe(Arch::X64, &["mscoree.dll"]);
        dotnet.dotnet = true;
        let mut b = bottle(vec![program(ProgramClass::App, Arch::X64)]);
        let steps = all_steps(&mut b, &dotnet, &[]);
        assert_eq!(steps, ["alternative-graphics", "compatible-graphics", "standard-sync"]);
    }

    #[test]
    fn direct3d12_seen_once_is_remembered() {
        let mut b = bottle(vec![program(ProgramClass::App, Arch::X64)]);
        let id = b.programs[0].id;
        let first = next_fix(&b, &b.programs[0], &pe(Arch::X64, &["d3d12.dll"]), &[]).unwrap();
        assert_eq!(first.id, FixId::UseDirect3d11);
        apply(&first, &mut b, id);
        let steps = all_steps(&mut b, &pe(Arch::X64, &[]), &[]);
        assert_eq!(steps, ["alternative-graphics", "compatible-graphics", "standard-sync"]);
    }

    #[test]
    fn installed_and_unknown_components_are_not_offered() {
        let mut b = bottle(vec![program(ProgramClass::App, Arch::X64)]);
        b.runtimes.insert("vc2022".into(), 1);
        assert_eq!(
            all_steps(&mut b, &pe(Arch::X64, &[]), &["vc2022", "nonsense"]),
            ["standard-sync"]
        );
    }

    #[test]
    fn settings_already_on_are_skipped() {
        let mut p = program(ProgramClass::Game, Arch::X86);
        p.settings = ProgramSettings {
            graphics: Graphics::Alternative,
            maths: Maths::Fast,
            hide_direct3d12: true,
            old_program_mode: true,
            ..Default::default()
        };
        let mut b = bottle(vec![p]);
        b.fast_sync = false;
        let before = b.clone();
        assert!(all_steps(&mut b, &pe(Arch::X86, &["d3d12.dll"]), &[]).is_empty());
        assert_eq!(b, before);
    }

    #[test]
    fn each_step_changes_what_it_says() {
        let check = |ids: &[FixId], expected: ProgramSettings, fast_sync: bool| {
            let mut b = bottle(vec![program(ProgramClass::Game, Arch::X86)]);
            let program = b.programs[0].id;
            for &id in ids {
                apply(&Fix { id, runtime: None }, &mut b, program);
            }
            assert_eq!(b.programs[0].settings, expected, "{ids:?}");
            assert_eq!(b.programs[0].fixes, ids);
            assert_eq!(b.fast_sync, fast_sync);
        };
        let start = ProgramSettings::default;
        check(&[FixId::AddRuntime], start(), true);
        check(
            &[FixId::UseDirect3d11],
            ProgramSettings {
                hide_direct3d12: true,
                ..start()
            },
            true,
        );
        let compatible = ProgramSettings {
            graphics: Graphics::Compatible,
            ..start()
        };
        check(&[FixId::CompatibleGraphics], compatible, true);
        let other = ProgramSettings {
            graphics: Graphics::Alternative,
            ..start()
        };
        check(&[FixId::AlternativeGraphics], other.clone(), true);
        // The other engine needs Direct3D 12 back.
        check(
            &[
                FixId::UseDirect3d11,
                FixId::CompatibleGraphics,
                FixId::AlternativeGraphics,
            ],
            other,
            true,
        );
        check(
            &[FixId::ExactMaths],
            ProgramSettings {
                maths: Maths::Exact,
                ..start()
            },
            true,
        );
        check(
            &[FixId::OldProgramMode],
            ProgramSettings {
                old_program_mode: true,
                ..start()
            },
            true,
        );
        check(&[FixId::StandardSync], start(), false);
    }

    #[test]
    fn each_step_starts_from_the_original_settings() {
        let mut p = program(ProgramClass::Game, Arch::X86);
        p.settings.apple_opengl = true;
        p.settings.performance_overlay = true;
        let start = p.settings.clone();
        let mut b = bottle(vec![p]);
        let id = b.programs[0].id;
        let mut seen = vec![];
        let game = pe(Arch::X86, &["d3d12.dll"]);
        while let Some(fix) = next_fix(&b, &b.programs[0], &game, &[]) {
            apply(&fix, &mut b, id);
            let mut alone = bottle(vec![program(ProgramClass::Game, Arch::X86)]);
            alone.programs[0].settings = start.clone();
            let other = alone.programs[0].id;
            apply(&fix, &mut alone, other);
            // Without hiding Direct3D 12, the compatible graphics would not be used at all.
            alone.programs[0].settings.hide_direct3d12 |= fix.id == FixId::CompatibleGraphics;
            assert_eq!(b.programs[0].settings, alone.programs[0].settings, "{}", fix.id);
            assert_eq!(b.fast_sync, alone.fast_sync, "{}", fix.id);
            seen.push(fix.id);
        }
        assert_eq!(seen.len(), 6);
    }

    #[test]
    fn a_choice_equal_to_an_earlier_step_stays() {
        let mut b = bottle(vec![program(ProgramClass::App, Arch::X86)]);
        let id = b.programs[0].id;
        let step = |b: &mut BottleFile, step| {
            apply(
                &Fix {
                    id: step,
                    runtime: None,
                },
                b,
                id,
            )
        };
        step(&mut b, FixId::ExactMaths);
        step(&mut b, FixId::OldProgramMode);
        step(&mut b, FixId::StandardSync);
        b.programs[0].settings.maths = Maths::Exact; // in Advanced, by hand
        let mut next = b.clone();
        undo_all(&mut b, id);
        assert_eq!(b.programs[0].settings.maths, Maths::Exact);
        assert!(b.fast_sync);
        step(&mut next, FixId::OldProgramMode);
        let s = &next.programs[0].settings;
        assert_eq!((s.maths, s.old_program_mode), (Maths::Exact, true));
    }

    #[test]
    fn undo_keeps_what_the_user_set() {
        let mut b = bottle(vec![program(ProgramClass::Game, Arch::X86)]);
        b.programs[0].settings.performance_overlay = true;
        b.programs[0].settings.env.insert("A".into(), "1".into());
        let before = b.clone();
        let id = b.programs[0].id;
        let steps = all_steps(&mut b, &pe(Arch::X86, &["d3d9.dll"]), &[]);
        assert_eq!(steps.len(), 4);
        let mut changed = b.clone();
        undo_all(&mut b, id);
        assert_eq!(b, before);

        // Changed by hand after the fixes.
        changed.programs[0].settings.graphics = Graphics::Compatible;
        changed.programs[0].settings.maths = Maths::Fast;
        undo_all(&mut changed, id);
        let s = &changed.programs[0].settings;
        assert_eq!(
            (s.graphics, s.maths, s.old_program_mode),
            (Graphics::Compatible, Maths::Fast, false)
        );
        assert!(changed.fast_sync && changed.programs[0].fixes.is_empty());
    }

    #[test]
    fn undo_restores_choices_made_before_the_fixes() {
        let choices: [fn(&mut ProgramSettings); 8] = [
            |s| s.graphics = Graphics::Compatible,
            |s| s.graphics = Graphics::Alternative,
            |s| s.maths = Maths::Exact,
            |s| s.maths = Maths::Fast,
            |s| s.hide_direct3d12 = true,
            |s| s.old_program_mode = true,
            |s| s.performance_overlay = true,
            |s| s.apple_opengl = true,
        ];
        for (i, choose) in choices.iter().enumerate() {
            let mut b = bottle(vec![program(ProgramClass::Game, Arch::X86)]);
            choose(&mut b.programs[0].settings);
            let (before, id) = (b.clone(), b.programs[0].id);
            assert!(!all_steps(&mut b, &pe(Arch::X86, &["d3d12.dll"]), &[]).is_empty());
            undo_all(&mut b, id);
            assert_eq!(b, before, "choice {i}");
        }
        let mut b = bottle(vec![program(ProgramClass::Game, Arch::X86)]);
        b.fast_sync = false;
        let (before, id) = (b.clone(), b.programs[0].id);
        all_steps(&mut b, &pe(Arch::X86, &["d3d12.dll"]), &[]);
        undo_all(&mut b, id);
        assert_eq!(b, before);
    }

    #[test]
    fn apple_opengl_goes_back_to_what_the_user_had() {
        use FixId::{AlternativeGraphics, CompatibleGraphics};
        for chosen in [false, true] {
            let mut b = bottle(vec![program(ProgramClass::Game, Arch::X64)]);
            b.programs[0].settings.apple_opengl = chosen;
            let (before, id) = (b.clone(), b.programs[0].id);
            let step = |b: &mut BottleFile, step| {
                apply(
                    &Fix {
                        id: step,
                        runtime: None,
                    },
                    b,
                    id,
                )
            };

            step(&mut b, CompatibleGraphics);
            step(&mut b, CompatibleGraphics);
            assert_eq!(b.programs[0].settings.apple_opengl, chosen);
            let mut one_step = b.clone();
            undo_all(&mut one_step, id);
            assert_eq!(one_step, before, "after one step, {chosen}");

            step(&mut b, AlternativeGraphics);
            assert_eq!(b.programs[0].settings.apple_opengl, chosen);
            let mut changed = b.clone();
            undo_all(&mut b, id);
            assert_eq!(b, before, "after both steps, {chosen}");

            // Changed by hand after the fixes.
            changed.programs[0].settings.apple_opengl = !chosen;
            undo_all(&mut changed, id);
            assert_eq!(changed.programs[0].settings.apple_opengl, !chosen);
        }
    }

    /// Goes over the table: a fix has failed and is gone, and later the person chooses the same in Advanced.
    #[test]
    fn what_a_failed_fix_had_set_can_be_chosen() {
        let fix = |id| Fix { id, runtime: None };
        for failed in setting_fixes() {
            let mut b = bottle(vec![program(ProgramClass::Game, Arch::X86)]);
            let id = b.programs[0].id;
            apply(&fix(failed), &mut b, id);
            (b.programs[0].fixes, b.programs[0].set_by_fix) = (Vec::new(), None);
            let chosen = b.clone();
            for others in [
                &[][..],
                &[FixId::UseDirect3d11],
                &[FixId::ExactMaths, FixId::StandardSync],
            ] {
                let tried = [&[failed][..], others].concat();
                for next in setting_fixes() {
                    let mut b = chosen.clone();
                    super::apply(&fix(next), &mut b, id, &tried);
                    assert_eq!(b.programs[0].fixes, [next]);
                    super::apply(&fix(FixId::OldProgramMode), &mut b, id, &tried);
                    undo_all(&mut b, id);
                    assert_eq!(b, chosen, "{failed}, then {next}");
                }
                let pe = pe(Arch::X86, &["d3d12.dll"]);
                let mut b = chosen.clone();
                while let Some(next) = super::next_fix(&b, &b.programs[0], &pe, &[], &tried) {
                    super::apply(&next, &mut b, id, &tried);
                    let (now, before) = (&b.programs[0].settings, &chosen.programs[0].settings);
                    let start = ProgramSettings::default();
                    assert!(
                        before.graphics == start.graphics || now.graphics == before.graphics,
                        "{next:?}"
                    );
                    assert!(before.maths == start.maths || now.maths == before.maths, "{next:?}");
                    assert!(now.hide_direct3d12 || !before.hide_direct3d12, "{next:?}");
                    assert!(now.old_program_mode || !before.old_program_mode, "{next:?}");
                    assert!(chosen.fast_sync || !b.fast_sync, "{next:?}");
                }
            }
        }
    }

    #[test]
    fn undo_leaves_other_programs_alone() {
        let mut b = bottle(vec![
            program(ProgramClass::App, Arch::X64),
            program(ProgramClass::App, Arch::X64),
        ]);
        let sync = Fix {
            id: FixId::StandardSync,
            runtime: None,
        };
        let (one, two) = (b.programs[0].id, b.programs[1].id);
        apply(&sync, &mut b, one);
        apply(&sync, &mut b, two);
        undo_all(&mut b, one);
        assert!(!b.fast_sync && b.programs[0].fixes.is_empty() && b.programs[1].fixes == [FixId::StandardSync]);
        undo_all(&mut b, two);
        assert!(b.fast_sync);
    }

    #[test]
    fn a_program_that_is_gone_changes_nothing() {
        let mut b = bottle(vec![program(ProgramClass::App, Arch::X64)]);
        let before = b.clone();
        apply(
            &Fix {
                id: FixId::StandardSync,
                runtime: None,
            },
            &mut b,
            ProgramId::new(),
        );
        undo_all(&mut b, ProgramId::new());
        assert_eq!(b, before);
    }

    proptest! {
        /// However many steps were taken, undoing leads back to the start, and the steps are offered again.
        #[test]
        fn undo_leads_back(
            game: bool, dotnet: bool, x86: bool, taken in 0usize..9,
            imports in proptest::sample::subsequence(vec!["d3d9.dll", "d3d11.dll", "d3d12.dll", "opengl32.dll"], 0..=4),
        ) {
            let arch = if x86 { Arch::X86 } else { Arch::X64 };
            let mut pe = pe(arch, &imports);
            pe.dotnet = dotnet;
            let class = if game { ProgramClass::Game } else { ProgramClass::App };
            let mut b = bottle(vec![program(class, arch)]);
            let (before, id) = (b.clone(), b.programs[0].id);
            let first = next_fix(&b, &b.programs[0], &pe, &[]);
            for _ in 0..taken {
                let Some(fix) = next_fix(&b, &b.programs[0], &pe, &[]) else { break };
                let last = b.clone();
                apply(&fix, &mut b, id);
                prop_assert!(b.programs[0].settings != last.programs[0].settings || b.fast_sync != last.fast_sync);
            }
            undo_all(&mut b, id);
            prop_assert_eq!(&b, &before);
            prop_assert_eq!(next_fix(&b, &b.programs[0], &pe, &[]), first);
        }
    }
}
