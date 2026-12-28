import CoreBindings
import Foundation

extension DemoState {
    static let shell: [DemoState] = [
        DemoState(name: "move-to-applications", isTranslocated: true),
        DemoState(name: "cannot-start", startupFailure: Demo.message(
            "mac-too-old", "This Mac needs a newer macOS",
            "\(Brand.name) needs macOS 26.6 or later. This Mac has macOS 26.5.2. Update macOS, then open \(Brand.name) again.",
            [.updateMac, .dismiss])),
        DemoState(name: "cannot-start-unsuitable", startupFailure: Demo.message(
            "mac-unsuitable", "This Mac cannot run Windows programs",
            "macOS says that a part \(Brand.name) needs is missing here. Install all updates of macOS, restart the Mac and open "
                + "\(Brand.name) again.", [.updateMac, .dismiss])),
        DemoState(name: "cannot-start-intel", startupFailure: Demo.message(
            "not-apple-silicon", "This Mac is not supported",
            "\(Brand.name) needs a Mac with Apple silicon. This one has an Intel processor, and no update can change that.", [.dismiss])),
        DemoState(name: "cannot-start-incomplete", startupFailure: Demo.incomplete),
        DemoState(name: "cannot-start-reported", startupFailure: Demo.incomplete) { $0.note = .init(text: Strings.Report.copied) },
        settingUp("welcome"),
        DemoState(
            name: "welcome-no-download",
            library: Library(engine: .missing(downloadBytes: 0, diskBytes: 2_500_000_000), programs: [], jobs: [])),
        waiting("welcome-waiting"),
        waiting("setup-waiting", Demo.job("setup", Brand.name, .downloading, kind: .setup, fraction: 0.41, detail: "120 of 295\u{A0}MB")),
        settingUp("setup-progress", Demo.job("setup", Brand.name, .downloading, kind: .setup, fraction: 0.41, detail: "120 of 295\u{A0}MB")),
        settingUp("setup-preparing", Demo.job("setup", Brand.name, .preparing, kind: .setup, detail: "Unpacking")),
        DemoState(
            name: "setup-failed-reported",
            library: Library(
                engine: Demo.noEngine, programs: [], jobs: [Demo.job("setup", Brand.name, .failed, kind: .setup, message: Demo.downloadFailed)])
        ) { $0.note = .init(text: Strings.Report.copied) },
        settingUp("setup-failed", Demo.job("setup", Brand.name, .failed, kind: .setup, message: Demo.downloadFailed)),
        DemoState(
            name: "engine-blocked",
            library: Library(
                engine: .broken(message: engineBlocked), programs: [], jobs: [])),
        update("looking", .looking),
        update("current", .upToDate),
        update("offered", .offered(Demo.release)),
        update("downloading", .downloading(0.6)),
        update("waiting", .waiting(["“Lantern Keep”", "“Paint”"])),
        update("failed", .failed(.refused)),
        update("needs-macos", .failed(.needsMacOS("28.0"))),
        DemoState(name: "new-version", library: Demo.library(Demo.handful), newVersion: Demo.release),
        DemoState(name: "new-version-start", library: Demo.library([]), newVersion: Demo.release),
        DemoState(name: "new-version-details", library: Demo.library(Demo.handful), newVersion: Demo.release) { $0.showsDetails = true },
        DemoState(name: "settings", surface: .settings) { $0.storage = Demo.storage },
        removal("removal", .ready(Demo.removal(of: Demo.handful))),
        removal("removal-one", .ready(Demo.removal(of: [Demo.rally]))),
        removal("removal-all-kinds", .ready(everyKind)),
        removal("removal-changed", .ready(Demo.removal(of: Demo.handful), hasChanged: true)),
        removal("removal-measuring", .measuring),
        removal("removal-running", .removing),
        removal("removal-unfinished", .unfinished(notRemoved, filesToo: false)),
        removal("removal-done", .done(staying: [])),
        removal("removal-done-stays", .done(staying: everyKind.withFiles.outOfTheData(of: everyKind.goes) + everyKind.stays)),
        removal("removal-done-some-deleted", .done(staying: [], someWereDeleted: true)),
        removal("removal-unfinished-files", .unfinished(notRemoved, filesToo: true)),
        DemoState(name: "leaving") { $0.removal = .done(staying: []) },
        DemoState(name: "help", surface: .help),
        DemoState(name: "acknowledgements", surface: .acknowledgements),
    ]

    static let helpTopics: [DemoState] = HelpTopic.allCases.map { DemoState(name: "help-\($0)", surface: .topic($0)) }

    private static func settingUp(_ name: String, _ job: JobView? = nil) -> DemoState {
        DemoState(name: name, library: Library(engine: Demo.noEngine, programs: [], jobs: job.map { [$0] } ?? []))
    }

    /// Something was dropped already.
    private static func waiting(_ name: String, _ job: JobView? = nil) -> DemoState {
        var state = settingUp(name, job)
        state.prepare = { $0.add(["/Users/you/Downloads/Ember Rally.zip"]) }
        return state
    }

    private static func update(_ name: String, _ stage: Updates.Stage) -> DemoState { DemoState(name: "update-\(name)", surface: .update(stage)) }

    private static func removal(_ name: String, _ removal: AppModel.Removal) -> DemoState {
        DemoState(name: name, surface: .removal) { $0.removal = removal }
    }

    private static var everyKind: RemovalView {
        func item(
            _ kind: RemovalKind, _ names: [String] = [], path: String? = nil, count: UInt32 = 0, bytes: UInt64? = nil, withOlderSaves: Bool = false
        ) -> RemovalItem { RemovalItem(kind: kind, names: names, path: path, count: count, bytes: bytes, withOlderSaves: withOlderSaves) }
        var view = Demo.removal(of: Demo.handful + Demo.family(["Level Editor", "Tidefall Server"]))
        view.goes.insert(contentsOf: [
            item(.movedLauncher, ["Lantern Keep"], path: "/Users/you/Desktop/Lantern Keep.app", count: 1, bytes: 300_000),
            item(.olderSaves, count: 7, bytes: 41_000_000),
            item(.notKept, ["Textsmith"], count: 12, bytes: 38_000_000), item(.notKept, ["Packrat"], count: 1, bytes: 900_000),
        ], at: view.goes.count - 3)
        // Of a damaged program.
        (view.withFiles[0].withOlderSaves, view.withFiles[0].path) = (true, "/Users/you/Library/Application Support/\(Brand.name)/bottles/1")
        view.withFiles[1].bytes = nil
        view.withFiles += [
            item(.leftFiles, ["Hollow Orchard"], path: "/Users/you/OpenCross/Files/Hollow Orchard", bytes: 5_100_000),
            item(.steamGames, path: "/Volumes/Games/SteamLibrary", bytes: 86_300_000_000),
            item(.steamGames, path: "/Users/you/OpenCross/Games/Steam", bytes: 4_000_000_000),
        ]
        view.stays = [
            item(.unknown, ["Holiday Pictures"], path: "/Users/you/OpenCross/Holiday Pictures"),
            item(.unknown, ["notes.txt"], path: "/Users/you/OpenCross/Files/notes.txt"),
            item(.steamFolder, path: "/Volumes/Old Disk/Steam"),
            item(.sharedCaches, bytes: 210_000_000),
        ]
        view.goesBytes += 80_200_000
        view.withFilesBytes += 90_305_100_000
        view.running = ["Lantern Keep", "Steam"]
        return view
    }

    private static let notRemoved = Demo.message(
        "not-removed", "Not everything was removed",
        "Still there: “/Users/you/Applications/OpenCross Apps/Lantern Keep.app”. \(Brand.name) goes on with this when it is opened again.",
        [.retry, .dismiss])

    private static var engineBlocked: UiMessage {
        var message = Demo.message(
            "engine-blocked", "macOS stopped the Windows engine",
            "macOS no longer accepts this engine. Programs cannot run until a newer engine is available.", [.showLog, .dismiss])
        message.logPath = "/Users/you/Library/Logs/OpenCross/engine.log"
        return message
    }
}

extension Demo {
    /// They find this version when they look. There is no app where they would put it.
    @MainActor static func updates(of model: AppModel, to release: Release, isKnown: Bool = true) -> Updates {
        let files = UpdateFiles(app: URL(filePath: "/nowhere/\(Brand.name).app"), bundleID: "\(Brand.bundleID).demo")
        return Updates(model: model, version: "0", files: files, available: isKnown ? release : nil) { release }
    }

    static let release = Release(
        version: "1.2",
        notes: """
            **Faster, and easier to read**

            - Programs open sooner after the first time, also those that bring a great many files with them.
            - Cards say when a program was opened last.
            - The [help](https://github.com/) explains how to bring back saves.
            """,
        archive: URL(filePath: "/"), size: 1, sha256: "")
}
