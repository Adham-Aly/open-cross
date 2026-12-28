import CoreBindings
import Foundation

/// Sample values that the demo states and tests are put together from.
enum Demo {
    static let engine = EngineView.ready(version: "0.9.0")
    static let noEngine = EngineView.missing(downloadBytes: 295_000_000, diskBytes: 2_500_000_000)

    static func program(
        _ id: String, _ name: String, icon: DemoIcon? = nil, bottle: String? = nil, state: RunState = .idle,
        lastOpened: UInt64? = nil, size: UInt64? = 180_000_000
    ) -> ProgramView {
        var view = ProgramView(
            id: id, bottle: bottle ?? "bottle-\(id)", name: name, iconPath: icon?.file, state: state,
            isMain: bottle == nil, isGame: false, isSteam: false, steamApp: nil, shown: true, launcherPath: "/Users/you/Applications/OpenCross Apps/\(name).app",
            bottleName: name, bottlePrograms: 1, sizeBytes: size, lastOpened: lastOpened, notice: nil, problem: nil,
            canUndoInstall: false, filesPath: "/Users/you/OpenCross/Files/\(name)", filesBytes: size, fixes: [], restartNeeded: false,
            settings: .defaults, folders: [])
        view.mainFile = "Game/\(name.split(separator: " ").first ?? "Program").exe"
        return view
    }

    static func job(
        _ id: String, _ title: String, _ phase: JobPhase, kind: UiJobKind = .install, icon: DemoIcon? = nil, fraction: Double? = nil,
        detail: String = "", message: UiMessage? = nil
    ) -> JobView {
        JobView(
            id: id, kind: kind, program: nil, title: title, iconPath: icon?.file, phase: phase, fraction: fraction, detail: detail,
            canCancel: phase.isActive, cancelling: false, installerVisible: false, quietMinutes: 0, added: [], message: message, choices: [], work: .installing)
    }

    static func offer(_ title: String, _ action: OfferAction, icon: DemoIcon? = nil, size: UInt64 = 1_600_000) -> Offer {
        Offer(
            path: "/Users/you/Downloads/\(title).exe", title: title, iconPng: icon?.data, action: action,
            detail: "\(action == .open ? "Program" : "Installer") · \(Format.bytes(size))", sizeBytes: size,
            suggestedBottle: nil, bottles: [], notice: nil, blocked: false, neededBytes: size, silent: action == .install,
            copiesFolder: nil)
    }

    static func needsSteam(_ step: SteamStep) -> SteamOffer {
        SteamOffer(explanation: "This game comes from Steam and usually needs it. Add Steam, sign in, and install the game there.", step: step)
    }

    static func message(_ code: String, _ title: String, _ body: String, _ actions: [UiAction]) -> UiMessage {
        UiMessage(code: code, title: title, body: body, actions: actions, detail: "", logPath: nil)
    }

    static let downloadFailed = message(
        "engine-download", "The download did not finish", "Check your internet connection. What was downloaded is kept.",
        [.retry, .useLocalFile, .copyReport])
    static func installerFailed(_ name: String) -> UiMessage {
        message(
            "installer-failed", "\(name) was not installed", "Its installer stopped with error 1603. Nothing was changed.",
            [.showInstaller, .retry, .copyReport, .showLog])
    }
    static func noWindow(_ name: String) -> UiMessage {
        message("no-window", "\(name) closed without opening a window", "What to try next:", [.tryFix, .copyReport, .showLog])
    }

    static func missingFiles(_ files: [String], of name: String = "Ember Rally") -> UiMessage {
        let isOne = files.count == 1
        let named = Strings.Common.list(files.map(Strings.Common.quoted), upTo: 4)
        var message = message(
            "missing-file", isOne ? "\(name) is missing a file" : "\(name) is not complete",
            isOne
                ? "“\(files[0])” did not come with it. Download \(name) again and drop the whole folder or archive here, or only the file."
                : "\(named) did not come with it. It needs its whole folder: download \(name) again, "
                    + "then drop the folder or archive here.",
            [.addFile, .copyReport, .showLog])
        message.missing = files
        return message
    }
    /// The folder has set-up files that may bring it.
    static var missingFileWithSetups: UiMessage {
        var message = missingFiles(["openal32.dll"])
        message.actions = [.addFile, .runSetupFiles, .copyReport, .showLog]
        return message
    }
    static var needsDebugFiles: UiMessage {
        var message = message(
            "needs-debug-files", "Ember Rally is a test version",
            "It needs “msvcp140d.dll”, which comes only with Microsoft’s Visual Studio. Ask the developer for the finished (Release) version. "
                + "If you have Visual Studio, add the file here.", [.addFile, .copyReport, .showLog])
        message.missing = ["msvcp140d.dll"]
        return message
    }
    static func report(_ name: String) -> String {
        """
        Report from: \(Brand.name) 1.1.0
        macOS: 26.6 (25G72), arm64
        Mac: Mac16,12, Apple M4
        Program: \(name)
        Starts: C:\\Programs\\\(name)\\Game.exe
        Kind: game, x64
        Engine: mach9-0.9.0
        Graphics: automatic
        Settings: usual
        Components: vcrun2022
        Fixes tried: compatible-graphics
        Outcome: no window, ended after 3 s with 0xc0000135
        Failure: missing file, fmod.dll, wanted by Game.exe

        The end of the log:
        err:module:import_dll Library fmod.dll (which is needed by L"C:\\Programs\\\(name)\\Game.exe") not found
        err:module:loader_init Importing dlls for L"C:\\Programs\\\(name)\\Game.exe" failed, status c0000135
        """
    }
    static func damaged(_ file: String) -> UiMessage {
        message("archive-damaged", "“\(file)” is damaged", "Download it again, then add the new file.", [.copyReport, .dismiss])
    }
    static let incomplete = message(
        "app-incomplete", "\(Brand.name) is not complete",
        "A part of it is missing. Try again. If that does not help, download \(Brand.name) again and replace this copy.",
        [.retry, .copyReport, .showLog])
    static func nothingNew(_ program: String) -> UiMessage {
        message(
            "nothing-new", "Nothing new was added", "\(program) already has these files. Nothing was changed.", [.copyReport, .dismiss])
    }
    static func nothingForIt(_ file: String, _ program: String) -> UiMessage {
        message(
            "nothing-for-it", "Nothing was added", "There is nothing in “\(file)” that belongs to \(program).", [.copyReport, .dismiss])
    }
    static let onlyAHelper = message(
        "wrong-program", "“EmberLauncher.exe” closed at once", "It may only be a helper of Ember Rally. Another file may be the right one.",
        [.chooseProgram, .tryFix, .copyReport, .showLog])
    static let needsComponent = message(
        "needs-component", "Ember Rally needs Visual C++ 2022",
        "OpenCross could not add it. Check your internet connection, then try again. Or download it from Microsoft and drop the file here.",
        [.retry, .addFile, .copyReport, .showLog])
    static func mayShowNothing(_ name: String) -> UiMessage {
        message(
            "no-picture", "Does \(name) show a picture?", "If its window stays empty, another graphics setting may help.",
            [.tryFix, .copyReport, .showLog])
    }
    static let didNotStart = message(
        "did-not-start", "Ember Rally does not start yet",
        "OpenCross tried to fix it, which did not help, and put your settings back. What to try next:",
        [.runSetupFiles, .chooseProgram, .tryFix, .copyReport, .showLog])
    /// The program itself had something to say.
    static let didNotStartAndSaidWhy = message(
        "did-not-start", "Ember Rally does not start yet",
        "Its last message was: “Invalid data detected. Please install the game again.” "
            + "OpenCross tried to fix it, which did not help, and put your settings back. What to try next:",
        [.runSetupFiles, .chooseProgram, .tryFix, .copyReport, .showLog])
    static func withoutWindow(_ name: String) -> UiMessage {
        message(
            "open-without-window", "\(name) is running without a window",
            "It may be finishing its work, or waiting in the background. If you no longer need it, stop it.", [.stop, .copyReport])
    }
    static func fromNewer(_ name: String) -> UiMessage {
        message(
            "from-newer", "\(name) comes from a newer Mac",
            "It was last used with a newer macOS or a newer \(Brand.name). Update both here, then it opens again. Until then nothing in it is changed.",
            [.updateMac])
    }
    static let engineUpdate = updating(job("engine", Brand.name, .downloading, kind: .setup, fraction: 0.45, detail: "134 of 295 MB"))
    static let engineUpdateFailed = updating(job("engine", Brand.name, .failed, kind: .setup, message: downloadFailed))
    static let engineUpdateFullDisk = updating(
        job("engine", Brand.name, .failed, kind: .setup, message: message(
            "disk-full", "There is not enough space",
            "\(Brand.name) needs about 2.5 GB. 1.2 GB is free. Free up some space, then try again.", [.retry, .copyReport])))
    private static func updating(_ job: JobView) -> JobView {
        var job = job
        job.work = .updating
        return job
    }
    static let savesBeforeUpdate = EarlierSaves(
        id: "before", from: 1_797_777_660, bytes: 2_300_000, kind: .beforeMacosUpdate, broughtBack: false, updatedSince: false)
    static let laterSaves = EarlierSaves(
        id: "later", from: 1_798_290_000, bytes: 2_400_000, kind: .beforeBringingBack, broughtBack: false, updatedSince: false)

    /// It could not go on with the newer engine. `reason`: where the person can do something about it.
    static func staysBehind(_ name: String, code: String = "engine-failed", reason: String? = nil) -> UiMessage {
        message(
            code, "\(name) runs as it did before the update",
            "It could not go on with the newer part that runs Windows programs. Nothing in it was changed." + (reason.map { " \($0)" } ?? ""),
            [.retry, .copyReport])
    }
    static func staysBehindFullDisk(_ name: String) -> UiMessage {
        staysBehind(
            name, code: "disk-full", reason: "It needs about 3 GB of free space, and 1.2 GB is free. Free up some space, then try again.")
    }
    static func notResponding(_ name: String) -> UiMessage {
        message(
            "not-responding", "\(name) is not responding", "It may only be busy. If nothing changes, stop it. Unsaved work in it will be lost.",
            [.stop, .tryFix, .copyReport])
    }

    enum Stall { case first, afterReopening, updating }
    /// Steam opens and opens.
    static func stalled(_ name: String, _ stall: Stall) -> UiMessage {
        let body = switch stall {
        case .first: "Nothing has happened for some minutes. You can keep waiting or open it again."
        case .afterReopening:
            "Nothing has happened for some minutes, and \(Brand.name) has already opened it again once. You can keep waiting or open it again yourself."
        case .updating:
            "\(name) is updating itself, and nothing has moved for some minutes. On a slow connection that can take long, so it is best to keep waiting."
        }
        return message("start-stalled", "\(name) does not finish opening", body, [.keepWaiting, .openAgain, .copyReport])
    }

    static let choices = {
        var choices = [
            FoundProgram(path: "Game/Game.exe", name: "Tidefall.exe", folder: "", iconPath: DemoIcon.tide.file),
            FoundProgram(path: "Game/Editor/Editor.exe", name: "Editor.exe", folder: "Editor", iconPath: DemoIcon.ledger.file),
            FoundProgram(path: "Game/Tools/Setup.exe", name: "Settings.exe", folder: "Tools", iconPath: nil),
        ]
        choices[0].isBest = true
        (choices[0].description, choices[1].description, choices[2].description) = ("Tidefall", "Level Editor", "Settings")
        return choices
    }()

    static let startFiles = [
        found("Ember.exe", "Ember Rally", icon: .rally, isBest: true), found("EmberLauncher.exe", "Launcher"), found("TrackEditor.exe", "Editor"),
        found("UnityCrashHandler64.exe", "Crash reporter", isLikely: false), found("unins000.exe", "Uninstaller", isLikely: false),
    ]
    private static func found(
        _ file: String, _ description: String, in folder: String = "", icon: DemoIcon? = nil, isBest: Bool = false, isLikely: Bool = true
    ) -> FoundProgram {
        var found = FoundProgram(path: "Game/\(file)", name: file, folder: folder, iconPath: icon?.file)
        (found.description, found.isBest, found.isLikely) = (description, isBest, isLikely)
        return found
    }

    static let setupFiles = [
        setupFile("VC_redist.x64.exe", in: "_CommonRedist/vcredist/2022", "Set-up for Microsoft Visual C++ 2022 (64-bit)", isLikely: true),
        setupFile("DXSETUP.exe", in: "_CommonRedist/DirectX/Jun2010", "Set-up for DirectX, for older games", isLikely: true),
        setupFile("PhysX-9.19.exe", in: "_CommonRedist/PhysX", "Set-up for NVIDIA PhysX", wasRun: true),
        setupFile("install.bat", in: "", "Runs the commands in “install.bat”"),
    ]
    static let manySetupFiles = setupFiles + (1...36).map { setupFile("part\($0).exe", in: "Redist", "Set-up for Language Pack \($0)") }
    private static func setupFile(
        _ file: String, in folder: String, _ name: String, isLikely: Bool = false, wasRun: Bool = false
    ) -> SetupFile {
        let description = folder.isEmpty ? file : "\(file) · \(folder)"
        return SetupFile(path: "Game/\(folder)/\(file)", name: name, description: description, isLikely: isLikely, wasRun: wasRun)
    }
    /// What a big folder brings.
    static let manyFiles = {
        var files = startFiles
        let tools = ["Sound Test", "Dedicated Server", "Settings", "Car Editor", "Replay Viewer", "Benchmark", "Mod Manager"]
        files += tools.map { found("\($0.replacing(" ", with: "")).exe", $0, in: "Tools") }
        files += (1...30).map { found("helper_\($0).exe", "Helper", in: "Engine/Binaries/Win64", isLikely: false) }
        return files
    }()

    static func places(of program: ProgramView) -> [PlaceView] {
        let size = program.sizeBytes ?? 0
        if program.isSteamGame {
            let path = "/Users/you/OpenCross/Games/Steam/steamapps/common/\(program.name)"
            return [PlaceView(kind: .ownFolder, title: program.name, path: path, bytes: 4_200_000_000)]
        }
        if program.isSteam { return [PlaceView(kind: .steamGames, title: "Steam", path: program.filesPath, bytes: size)] }
        let drive = "/Users/you/Library/Application Support/OpenCross/Bottles/\(program.bottle)/drive_c"
        return [
            PlaceView(kind: .appData, title: program.name, path: "\(drive)/users/you/AppData/LocalLow/Northwind/\(program.name)", bytes: 2_400_000),
            PlaceView(kind: .files, title: program.name, path: program.filesPath, bytes: 16_000_000),
            PlaceView(kind: .ownFolder, title: program.name, path: "\(drive)/Programs/\(program.name)", bytes: size),
        ]
    }

    /// "LibreOffice" has documents, and "Viewer" has saved nothing.
    static func removeOffer(for program: ProgramView, in library: [ProgramView]) -> RemoveOffer {
        let others = library.filter { $0.bottle == program.bottle && $0.id != program.id }
        let size = program.sizeBytes ?? 0
        let saves = program.name == "Viewer" ? [] : places(of: program).filter { $0.kind == .appData }
        var offer = RemoveOffer(
            name: program.name, programs: program.isSteam ? [] : others.map(\.name), running: program.isBusy, saves: saves,
            savesBytes: saves.reduce(0) { $0 + $1.bytes }, documents: nil, games: nil,
            leftOut: nil, unread: [], programBytes: size, totalBytes: size, copyBytes: 0)
        if program.name == "LibreOffice" { offer.documents = DocumentsOffer(count: 12, bytes: 16_000_000, path: program.filesPath) }
        if program.isSteam {
            offer.programBytes = 1_300_000_000
            offer.savesBytes = 4_100_000
            offer.games = GamesOffer(
                path: program.filesPath, bytes: size, names: others.filter { $0.steamApp != nil }.map(\.name), hasSaves: true,
                folders: [GamesFolder(path: program.filesPath, bytes: size, stays: [], away: false)])
        }
        switch program.id {
        case "caches": offer.leftOut = LeftOutOffer(count: 12, bytes: 52_000_000, names: ["Tools", "Plugins", "bin", "Updater"])
        case "closed": offer.unread = ["\(program.filesPath)/Documents"]
        case "steam" where others.count > 20:
            offer.games?.folders = [
                GamesFolder(path: program.filesPath, bytes: size - 41_000_000_000, stays: [], away: false),
                GamesFolder(path: "/Volumes/Games/SteamLibrary", bytes: 41_000_000_000, stays: ["Backup.zip", "Photos"], away: false),
                GamesFolder(path: "/Volumes/Games/Steam 2", bytes: 0, stays: ["Films", "Music"], away: false),
                GamesFolder(path: "/Volumes/Old Disk/Steam", bytes: 0, stays: [], away: true),
            ]
        default: break
        }
        offer.copyBytes = offer.savesBytes + (offer.documents?.bytes ?? 0)
        offer.totalBytes = offer.programBytes + offer.savesBytes + (offer.documents?.bytes ?? 0) + (offer.games?.bytes ?? 0)
        return offer
    }

    static func savesCopy(_ name: String, path: String, programs: [String]) -> SavesCopy {
        SavesCopy(path: path, name: name, made: 1_798_000_000, bytes: 2_400_000, programs: programs)
    }

    static let fixes = [
        FixOffer(
            id: "use-direct3d11", title: "Switch the graphics version",
            explanation: "Uses Direct3D 11 instead of 12. Many games run better with it."),
        FixOffer(
            id: "compatible-graphics", title: "Compatible graphics",
            explanation: "Slower, but draws some programs correctly that otherwise look wrong or stay black."),
        FixOffer(
            id: "standard-sync", title: "Safer timing",
            explanation: "Can stop random freezes. Can make games slower."),
    ]

    static let storage = StorageView(
        engineBytes: 1_900_000_000, downloadsBytes: 312_000_000, filesDir: "/Users/you/OpenCross",
        launchersDir: "/Users/you/Applications/OpenCross Apps", steamDir: "/Users/you/OpenCross/Games/Steam",
        licencesDir: "/Users/you/Library/Application Support/OpenCross/licences")

    static func removal(of programs: [ProgramView]) -> RemovalView {
        let bottles = Dictionary(grouping: programs.filter(\.shown), by: \.bottle).values.sorted { $0[0].name < $1[0].name }
        func item(_ kind: RemovalKind, _ names: [String] = [], path: String? = nil, count: Int = 0, bytes: UInt64? = nil) -> RemovalItem {
            RemovalItem(kind: kind, names: names, path: path, count: UInt32(count), bytes: bytes, withOlderSaves: false)
        }
        var goes = bottles.enumerated().map { item(.program, $1.map(\.name), count: $1.count, bytes: 1_300_000_000 + UInt64($0) * 210_000_000) }
        goes += [
            item(.engine, path: "/Users/you/Library/Application Support/\(Brand.name)", bytes: 2_600_000_000),
            item(.launchers, path: "/Users/you/Applications/\(Brand.launchersFolder)", count: programs.count(where: \.shown), bytes: 1_800_000),
            item(.settings), item(.caches, bytes: 24_000_000), item(.crashReports, count: 2, bytes: 90_000),
        ]
        let files = bottles.enumerated().map { index, programs in
            item(.files, programs.map(\.name), path: programs[0].filesPath, count: programs.count, bytes: 2_400_000 + UInt64(index) * 14_000_000)
        }
        func sum(_ items: [RemovalItem]) -> UInt64 { items.reduce(0) { $0 + ($1.bytes ?? 0) } }
        return RemovalView(goes: goes, goesBytes: sum(goes), withFiles: files, withFilesBytes: sum(files), stays: [], running: [])
    }

    /// When the pictures are taken, so that they say the same every day.
    static let now = Date(timeIntervalSince1970: 1_798_185_600)
    private static func daysAgo(_ days: UInt64) -> UInt64 { 1_798_185_600 - days * 86_400 }

    static let notepad = program("notepad", "Notepad++", icon: .editor, lastOpened: 1_798_100_000)
    static let sevenZip = program("7zip", "7-Zip", icon: .archive, lastOpened: 1_798_000_000, size: 6_000_000)

    static var steam: ProgramView {
        var steam = program("steam", "Steam", icon: .store, lastOpened: 1_798_090_000, size: 86_000_000_000)
        (steam.isSteam, steam.mainFile) = (true, nil)
        steam.bottlePrograms = 2
        return steam
    }
    static var steamGame: ProgramView {
        var game = program("game", "The Long Road to the Northern Lighthouse", icon: .tide, bottle: "bottle-steam")
        // The core says so of everything in Steam's place.
        game.isSteam = true
        (game.steamApp, game.mainFile) = (440, nil)
        game.isGame = true
        game.bottlePrograms = 2
        game.bottleName = "Steam"
        return game
    }

    static var programs: [ProgramView] {
        [
            notepad, sevenZip, steam, steamGame,
            program("putty", "PuTTY", icon: .pixel, lastOpened: 1_797_500_000),
            program("audacity", "Audacity", icon: .audio),
            program("office", "LibreOffice", icon: .copper),
            program("tool", "Old Label Printer"),
        ]
    }

    static func library(_ programs: [ProgramView] = programs, jobs: [JobView] = []) -> Library {
        Library(engine: engine, programs: programs, jobs: jobs)
    }

    // MARK: Invented programs

    static let withOtherWays: ProgramView = {
        var view = program("tide-client", "Iron Tide", icon: .tide)
        (view.canFix, view.ways) = (false, [.chooseProgram, .addFile])
        return view
    }()
    static let lantern = game(.lantern, "Lantern Keep", daysAgo: 0)
    static let rally = game(.rally, "Ember Rally", daysAgo: 1)
    static let tide = game(.tide, "Tidefall", daysAgo: 4)
    static let moth = game(.moth, "Midnight Courier", daysAgo: 5)
    static let editor = program("editor", "Textsmith", icon: .editor, lastOpened: daysAgo(0) - 60)
    static let audio = program("audio", "Waveroom", icon: .audio, lastOpened: daysAgo(3))
    static let archive = program("archive", "Packrat", icon: .archive, lastOpened: daysAgo(7))
    static let pixel = program("pixel", "Easy Paint 98", icon: .pixel, lastOpened: daysAgo(20))
    static let ledger = program("ledger", "Home Ledger", icon: .ledger, lastOpened: daysAgo(400))
    static let printer = program("printer", "Label Printer")
    static let handful = [lantern, editor, rally, archive, audio]

    private static func game(_ icon: DemoIcon, _ name: String, daysAgo days: UInt64) -> ProgramView {
        var game = program(icon.rawValue, name, icon: icon, lastOpened: daysAgo(days))
        game.isGame = true
        return game
    }

    /// Steam with its games, the first of them opened last.
    static func steam(games count: Int, isRunning: Bool = false) -> [ProgramView] {
        let games: [(DemoIcon, String)] = [
            (.orchard, "Hollow Orchard"), (.planet, "Low Orbit"), (.copper, "Copper Moon"), (.tide, "Tidefall II"),
            (.moth, "The Long Road to the Northern Lighthouse"), (.rally, "Dust Circuit"), (.lantern, "Gatehouse"),
        ]
        var steam = steam
        steam.lastOpened = daysAgo(2)
        steam.state = isRunning ? .running : .idle
        steam.bottlePrograms = UInt32(count) + 1
        return [steam] + (0..<count).map { index in
            let (icon, name) = games[index % games.count]
            let isAgain = index >= games.count
            var game = program(
                "steam-\(index)", isAgain ? "\(name) \(index / games.count + 1)" : name, icon: icon, bottle: steam.bottle,
                state: isRunning && index == 0 ? .running : .idle, lastOpened: index < 4 ? daysAgo(UInt64(index) + 3) : nil)
            game.isGame = true
            game.isSteam = true
            (game.steamApp, game.mainFile) = (UInt32(index + 1), nil)
            game.bottleName = "Steam"
            return game
        }
    }

    /// What one installer brought besides its main program.
    static func family(_ names: [String]) -> [ProgramView] {
        names.map { program($0, $0, bottle: tide.bottle, lastOpened: daysAgo(9)) }.map {
            var program = $0
            program.bottleName = tide.name
            return program
        }
    }
}
