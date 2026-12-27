import CoreBindings

extension DemoState {
    static let program: [DemoState] = [
        fix("fix", notepad(fixes: 1), offer: Demo.fixes[1]),
        fix("fix-first", Demo.notepad, offer: Demo.fixes[0]),
        fix("fix-applying", Demo.notepad, offer: component, stage: .applying(job: componentJob.id), jobs: [componentJob]),
        fix("fix-applied", Demo.notepad, offer: Demo.fixes[0], stage: .applied),
        fix("fix-applied-game", Demo.steamGame, offer: Demo.fixes[0], stage: .applied),
        fix("fix-applied-open", opened(Demo.notepad), offer: Demo.fixes[0], stage: .applied),
        fix("fix-none", Demo.notepad, offer: nil),
        fix("fix-other-ways", Demo.withOtherWays, offer: nil),
        delete("delete", smallGame),
        delete("delete-documents", office),
        delete("delete-steam", Demo.steam, among: Demo.steam(games: 9)),
        delete("delete-steam-many", crowdedSteam[0], among: crowdedSteam),
        delete("delete-running", opened(smallGame)),
        delete("delete-shared", withFolder, among: [withFolder, Demo.program("viewer", "Level Viewer", icon: .moth, bottle: withFolder.bottle)]),
        delete("delete-no-saves", Demo.program("viewer", "Viewer", icon: .moth)),
        delete("delete-left-out", Demo.program("caches", "Hollow Orchard", icon: .moth)),
        delete("delete-only-caches", Demo.program("caches", "Viewer", icon: .moth)),
        delete("delete-incomplete", Demo.program("closed", "Textsmith", icon: .editor)),
        delete("delete-unknown", Demo.program("locked", "Locked", icon: .moth)),
        delete("delete-long", Demo.program("long", longName)),
        delete("delete-copied", smallGame, .asked(copy: "/Users/you/Desktop/Ember Rally Saves")),
        delete("deleting", smallGame, .deleting),
        DemoState(name: "saves-back", library: Demo.library([smallGame])) { $0.sheet = .savesBack(smallGame, copyOfSaves(for: [smallGame.id])) },
        DemoState(name: "saves-back-other", library: Demo.library([opened(office)])) { $0.sheet = .savesBack(opened(office), copyOfSaves(for: [])) },
        earlier("earlier-saves", [withSaves()]),
        earlier("earlier-saves-open", [opened(withSaves())]),
        earlier("earlier-saves-several", [withSaves(several)]),
        earlier("earlier-saves-back-again", [withSaves(broughtBackAgain)]),
        earlier("earlier-saves-app", [withSaves([afterAppUpdate])]),
        earlier("earlier-saves-shared", sharedSaves),
        earlier("earlier-saves-updated", [withSaves([updatedSince])]),
        earlier("earlier-saves-steam", [steamSaves] + Demo.steam(games: 3).dropFirst()),
        earlier("earlier-saves-working", [withSaves()], isWorking: true),
        detailsOfSaves("inspector-earlier-saves", [withSaves()]),
        detailsOfSaves("inspector-earlier-saves-several", [withSaves(several)]) { $0.note = .init(text: savesAreBack) },
        detailsOfSaves("inspector-earlier-saves-large", [withSaves([large])]),
        detailsOfSaves("inspector-earlier-saves-large-shared", sharedSaves.map { withSaves([Demo.laterSaves, large], $0) }),
        DemoState(name: "undo") { $0.sheet = .undo(Demo.notepad) },
        DemoState(name: "undo-open", library: Demo.library([opened(Demo.notepad)])) { $0.sheet = .undo(opened(Demo.notepad)) },
        DemoState(name: "rename") { $0.sheet = .rename(Demo.notepad) },
        DemoState(name: "rename-long") { $0.sheet = .rename(Demo.program("long", longName)) },
        DemoState(name: "advanced") { $0.sheet = .advanced(Demo.notepad) },
        DemoState(name: "advanced-older-engine") { $0.sheet = .advanced(onOlderEngine) },
        DemoState(name: "advanced-automatic") { $0.sheet = .advanced(switched) },
        DemoState(name: "remove-additions", library: Demo.library(DemoState.added)) {
            if let rally = $0.program(Demo.rally.id) { $0.sheet = .removeAdditions(rally) }
        },
        DemoState(name: "advanced-changed", library: Demo.library(changed)) { $0.sheet = .advanced(changed[0]) },
        DemoState(name: "command") { $0.sheet = .command(Demo.notepad) },
        DemoState(name: "report") { $0.sheet = .report(.init(name: Demo.rally.name, text: Demo.report(Demo.rally.name))) },
    ]

    private static func fix(
        _ name: String, _ program: ProgramView, offer: FixOffer?, stage: AppModel.FixStage = .offered, jobs: [JobView] = []
    ) -> DemoState {
        DemoState(name: name, library: Demo.library([program], jobs: jobs)) {
            $0.sheet = .fix(program, offer, stage)
        }
    }

    // MARK: Saves from before an update

    private static func earlier(_ name: String, _ programs: [ProgramView], isWorking: Bool = false) -> DemoState {
        DemoState(name: name, library: Demo.library(programs)) { $0.sheet = .earlierSaves(programs[0], isWorking: isWorking) }
    }
    private static func detailsOfSaves(_ name: String, _ programs: [ProgramView], _ change: @escaping @MainActor (AppModel) -> Void = { _ in }) -> DemoState {
        DemoState(name: name, library: Demo.library(programs)) {
            $0.showDetails(of: programs[0].id)
            change($0)
        }
    }
    private static func withSaves(_ copies: [EarlierSaves] = [Demo.savesBeforeUpdate], _ program: ProgramView = Demo.rally) -> ProgramView {
        var program = program
        program.earlierSaves = copies
        return program
    }
    private static var several: [EarlierSaves] { [Demo.laterSaves, broughtBack(Demo.savesBeforeUpdate)] }
    private static var broughtBackAgain: [EarlierSaves] { [broughtBack(Demo.laterSaves), Demo.savesBeforeUpdate] }
    private static func broughtBack(_ copy: EarlierSaves) -> EarlierSaves {
        var copy = copy
        copy.broughtBack = true
        return copy
    }
    private static var afterAppUpdate: EarlierSaves {
        var copy = Demo.savesBeforeUpdate
        copy.kind = .beforeAppUpdate
        return copy
    }
    private static var updatedSince: EarlierSaves {
        var copy = Demo.savesBeforeUpdate
        copy.updatedSince = true
        return copy
    }
    private static var large: EarlierSaves {
        var copy = Demo.savesBeforeUpdate
        copy.bytes = 3_200_000_000
        return copy
    }
    private static var sharedSaves: [ProgramView] { ([Demo.tide] + Demo.family(["Level Editor", "Tidefall Server"])).map { withSaves(program: $0) } }
    private static func withSaves(program: ProgramView) -> ProgramView { withSaves([Demo.savesBeforeUpdate], program) }
    private static var steamSaves: ProgramView { withSaves(program: Demo.steam) }
    private static var savesAreBack: String {
        Strings.EarlierSaves.done(Demo.rally.name, Demo.savesBeforeUpdate, at: Format.dayAndTime(Demo.savesBeforeUpdate.from))
    }

    private static var switched: ProgramView {
        var program = Demo.notepad
        program.graphicsInUse = GraphicsInUse(set: .compatible, chosenBy: .afterFailedStart)
        return program
    }

    private static func notepad(fixes count: Int) -> ProgramView {
        var notepad = Demo.notepad
        notepad.fixes = Demo.fixes.prefix(count).map(\.title)
        return notepad
    }

    private static func opened(_ program: ProgramView) -> ProgramView {
        var program = program
        program.state = .running
        return program
    }

    private static let component = FixOffer(
        id: "add-runtime", title: "Add a missing Windows component",
        explanation: "Notepad++ needs Microsoft Visual C++ 2013. \(Brand.name) can download it from Microsoft.")

    private static func delete(
        _ name: String, _ program: ProgramView, _ stage: AppModel.DeleteStage = .asked(), among programs: [ProgramView]? = nil
    ) -> DemoState {
        DemoState(name: name, library: Demo.library(programs ?? [program])) { $0.sheet = .delete(program, stage) }
    }

    private static let smallGame = Demo.rally
    private static let office = Demo.program("office", "LibreOffice", icon: .editor, size: 1_100_000_000)
    private static var withFolder: ProgramView {
        var program = Demo.tide
        program.folders = [FolderView(letter: "M:", path: "/Users/you/Mods", writable: true)]
        program.bottlePrograms = 2
        return program
    }
    private static func copyOfSaves(for programs: [String]) -> SavesCopy {
        Demo.savesCopy("Ember Rally", path: "/Users/you/Desktop/Ember Rally Saves", programs: programs)
    }

    private static let componentJob = Demo.job(
        "component", "Microsoft Visual C++ 2013", .downloading, kind: .component, fraction: 0.42, detail: "5.8 of 13.9\u{A0}MB")

    /// Steam is open, has many games, and the size of their folder is still being added up.
    private static let crowdedSteam: [ProgramView] = {
        var steam = opened(Demo.steam)
        steam.filesBytes = nil
        let games = (1...24).map { number in
            var game = Demo.program("game-\(number)", number == 2 ? longName : "Game \(number)", icon: .tide, bottle: steam.bottle)
            game.steamApp = UInt32(number)
            return game
        }
        return [steam] + games
    }()

    private static let longName = "The Complete and Unabridged Adventures of the Northern Lighthouse Keepers, Collector's Edition"

    /// Its setting is from a Mac whose engine has it.
    private static let onOlderEngine: ProgramView = {
        var program = Demo.notepad
        (program.hasAlternativeGraphics, program.settings.graphics) = (false, "alternative")
        program.graphicsInUse = GraphicsInUse(set: .usual, chosenBy: .automatic)
        return program
    }()

    /// Every kind of row in Advanced, among them two that cannot be saved.
    private static let changed: [ProgramView] = {
        var program = Demo.program("changed", longName)
        program.settings.graphics = "alternative"
        program.settings.maths = "exact"
        program.settings.language = "ja_JP"
        program.settings.arguments = "-windowed -width 1920 -height 1080 --config \"C:\\Games\\Lighthouse\\settings.ini\""
        program.settings.environment = ["LOG_LEVEL=3", "log_level=4", "=a value without a name"]
        return [program, Demo.program("changed-2", "Level Editor", bottle: program.bottle)]
    }()
}
