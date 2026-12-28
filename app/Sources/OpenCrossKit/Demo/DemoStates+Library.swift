import CoreBindings

extension DemoState {
    static let libraryStates: [DemoState] = cards + additions + steam + searches + details

    // MARK: Cards

    private static let cards: [DemoState] = [
        DemoState(name: "empty", library: Demo.library([])),
        DemoState(name: "empty-drop", library: Demo.library([]), style: CaptureStyle(dropped: .add(["a"], .game))),
        DemoState(name: "empty-drop-refused", library: Demo.library([]), style: CaptureStyle(dropped: .add(["a.pdf"], .unusableFile))),
        DemoState(name: "library", library: Demo.library(opened(Demo.handful, .running, Demo.lantern)), style: hovering(Demo.rally)) {
            $0.selection = Demo.editor.id
        },
        DemoState(name: "library-one", library: Demo.library([Demo.lantern])),
        DemoState(name: "library-job", library: Demo.library([], jobs: [copper])),
        DemoState(name: "library-running", library: Demo.library(running, jobs: [copper, asking, failed])) { $0.selection = Demo.lantern.id },
        DemoState(name: "library-programs", library: Demo.library(families)) { $0.selection = "tide" },
        DemoState(name: "library-names", library: Demo.library(names)) { $0.selection = "longest" },
        DemoState(name: "library-icons", library: Demo.library([Demo.pixel, Demo.ledger, Demo.printer, nameless, Demo.archive])),
        DemoState(name: "library-many", library: Demo.library(many(100))) { $0.selection = "many-41" },
        DemoState(name: "library-drop", library: Demo.library(Demo.handful), style: CaptureStyle(dropped: .add(["a.exe"], .installer))),
        DemoState(name: "library-drop-refused", library: Demo.library(Demo.handful), style: CaptureStyle(dropped: .add(["a"], .unusableFolder))),
        DemoState(
            name: "library-drop-card", library: Demo.library(Demo.handful),
            style: CaptureStyle(dropped: .give(["a.dll"], to: Demo.rally))),
        DemoState(name: "library-unfocused", library: Demo.library(Demo.handful), style: CaptureStyle(isInFront: false)),
    ]

    private static func hovering(_ program: ProgramView) -> CaptureStyle { CaptureStyle(hovered: program.id) }

    private static func opened(_ programs: [ProgramView], _ state: RunState, _ which: ProgramView) -> [ProgramView] {
        changed(programs, which) { $0.state = state }
    }

    private static func changed(_ programs: [ProgramView], _ which: ProgramView, _ change: (inout ProgramView) -> Void) -> [ProgramView] {
        programs.map { program in
            var program = program
            if program.id == which.id { change(&program) }
            return program
        }
    }

    private static let copper = Demo.job("job-installing", "Copper Moon", .installing, icon: .copper, fraction: 0.62)
    private static let failed = Demo.job("job-failed", "Hollow Orchard", .failed, icon: .orchard, message: Demo.installerFailed("Hollow Orchard"))
    private static var asking: JobView {
        var job = Demo.job("job-asking", "Low Orbit", .preparing, icon: .planet)
        job.choices = Demo.choices
        return job
    }

    /// Every state of a program.
    private static var running: [ProgramView] {
        let programs = opened(opened([Demo.rally, Demo.lantern, Demo.tide, Demo.editor, Demo.audio], .starting, Demo.rally), .running, Demo.lantern)
        return changed(changed(programs, Demo.tide) { $0.problem = Demo.noWindow($0.name) }, Demo.editor) {
            $0.notice = "Checking for updates inside the program does not work here."
        }
    }

    /// Installers that brought more than one program.
    private static var families: [ProgramView] {
        let tools = Demo.family(["Level Editor", "Tidefall Server"])
        var viewer = Demo.program("viewer", "Textsmith Viewer", icon: .ledger, bottle: Demo.editor.bottle)
        viewer.state = .running
        return [Demo.tide] + tools + [Demo.editor, viewer, Demo.audio]
    }

    private static let nameless: ProgramView = {
        var game = Demo.program("nameless", "Old Arcade Game")
        game.isGame = true
        return game
    }()

    /// Long names, names without a space to break at, and other scripts; none of them measured or opened yet.
    private static var names: [ProgramView] {
        let icons: [DemoIcon] = [.lantern, .editor, .moth, .audio, .archive, .orchard, .tide, .copper]
        return [
            ("longest", "The Extraordinary Adventures of Captain Hieronymus and the Clockwork Lighthouse: Definitive Edition"),
            ("no-space", "Donaudampfschifffahrtsgesellschaftskapitänsverwaltungsprogramm"),
            ("japanese", "三國志・戦略版 日本語マニュアル付き完全版"),
            ("arabic", "محرر النصوص العربي المتقدم"),
            ("russian", "Блокнот для разработчиков"),
            ("thai", "โปรแกรมแก้ไขข้อความภาษาไทย"),
            ("korean", "한글과컴퓨터 오피스"),
            ("short", "R"),
        ].enumerated().map { index, name in
            var program = Demo.program(name.0, name.1, icon: icons[index], size: nil)
            if name.0 == "arabic" || name.0 == "longest" { program.state = .running }
            return program
        }
    }

    private static func many(_ count: Int) -> [ProgramView] {
        let samples = [
            Demo.lantern, Demo.editor, Demo.rally, Demo.audio, Demo.tide, Demo.archive, Demo.moth, Demo.pixel, Demo.ledger, Demo.printer,
        ]
        return Demo.steam(games: 12) + (0..<count - 13).map { index in
            var program = samples[index % samples.count]
            program.id = "many-\(index)"
            program.bottle = "bottle-\(program.id)"
            program.lastOpened = 1_798_170_000 - UInt64(index) * 13_600
            if index >= samples.count { program.name += " \(index / samples.count + 1)" }
            return program
        }
    }

    // MARK: Giving a program something

    static let additions: [DemoState] = [
        DemoState(name: "library-work", library: Demo.library(changing, jobs: works)) { $0.selection = nil },
        DemoState(name: "library-work-steam", library: Demo.library(changingInSteam, jobs: [work("w", .adding, on: "steam-1", 0.4)])),
        DemoState(name: "library-done", library: Demo.library(Demo.handful)) {
            $0.justDone = [Demo.editor.id: .adding, Demo.rally.id: .updating]
        },
        DemoState(name: "inspector-work", library: Demo.library(changing, jobs: works)) { $0.showDetails(of: Demo.lantern.id) },
        DemoState(name: "inspector-work-failed", library: Demo.library(changing, jobs: works)) { $0.showDetails(of: Demo.archive.id) },
        DemoState(name: "inspector-fixing", library: Demo.library(changing)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-missing", library: missing(["fmod.dll"])) { $0.showDetails(of: Demo.rally.id) },
        DemoState(
            name: "inspector-missing-many",
            library: missing(["fmod.dll", "fmodstudio.dll", "steam_api64.dll", "bink2w64.dll", "PhysX_64.dll", "PhysXCommon_64.dll", "zlib1.dll"])
        ) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-missing-two", library: missing(["fmod.dll", "fmodstudio.dll"])) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-missing-work", library: missing(["fmod.dll"], work: work("w", .adding, on: Demo.rally.id, 0.6))) {
            $0.showDetails(of: Demo.rally.id)
        },
        DemoState(name: "inspector-missing-setups", library: with(Demo.missingFileWithSetups)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-debug", library: with(Demo.needsDebugFiles)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-did-not-start", library: with(Demo.didNotStart)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-did-not-start-said", library: with(Demo.didNotStartAndSaidWhy)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-needs-component", library: with(Demo.needsComponent)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-no-picture", library: Demo.library(emptyWindow)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-not-responding", library: Demo.library(stuck)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-without-window", library: Demo.library(withoutWindow)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-news", library: Demo.library(news)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-newer", library: Demo.library(newer)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-earlier", library: earlier(Demo.staysBehind(Demo.rally.name))) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-earlier-full", library: earlier(Demo.staysBehindFullDisk(Demo.rally.name))) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-earlier-trying", library: earlier(Demo.staysBehind(Demo.rally.name))) {
            $0.showDetails(of: Demo.rally.id)
            $0.moving = [Demo.rally.bottle]
        },
        DemoState(name: "library-newer", library: Demo.library(newer)) { $0.selection = Demo.rally.id },
        DemoState(name: "library-update", library: Demo.library(Demo.handful, jobs: [Demo.engineUpdate])),
        DemoState(name: "library-update-failed", library: Demo.library(Demo.handful, jobs: [Demo.engineUpdateFailed])),
        DemoState(name: "library-update-full", library: Demo.library(Demo.handful, jobs: [Demo.engineUpdateFullDisk])),
        DemoState(name: "empty-update", library: Demo.library([], jobs: [Demo.engineUpdate])),
        DemoState(name: "library-note", library: Demo.library(Demo.handful)) { $0.note = .init(text: Strings.Home.copied("Ember Rally")) },
        DemoState(name: "library-nothing-new", library: Demo.library(Demo.handful)) {
            $0.note = .init(text: Demo.nothingNew("Ember Rally").body, job: "j", files: ["/d/Ember Rally.zip"])
        },
        DemoState(name: "library-nothing-for-it", library: Demo.library(Demo.handful)) {
            $0.note = .init(text: Demo.nothingForIt("Read Me.zip", "Ember Rally").body, job: "j")
        },
        DemoState(name: "inspector-helper", library: with(Demo.onlyAHelper)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "inspector-more", library: Demo.library(manyMore)) { $0.showDetails(of: Demo.rally.id) },
        DemoState(name: "start-file", library: Demo.library(Demo.handful)) { $0.sheet = .startFile(Demo.rally, Demo.startFiles) },
        DemoState(name: "inspector-additions", library: Demo.library(added)) { $0.showDetails(of: Demo.rally.id) },
    ]

    private static func work(_ id: String, _ work: JobWork, on program: String, _ fraction: Double?) -> JobView {
        var job = Demo.job(id, "Tools", .installing, kind: .addition, fraction: fraction)
        (job.program, job.work) = (program, work)
        return job
    }

    /// Something is done to every one of them.
    private static var changing: [ProgramView] {
        changed(opened(Demo.handful, .starting, Demo.rally), Demo.rally) { $0.fixing = true }
    }
    private static var works: [JobView] {
        var asking = work("w2", .adding, on: Demo.audio.id, nil)
        asking.question = .unclear(name: "Extras.zip")
        var failed = work("w3", .adding, on: Demo.archive.id, nil)
        // A file that could not be added has no place on the card.
        (failed.kind, failed.phase, failed.message) = (.component, .failed, Demo.diskFull)
        return [work("w0", .installing, on: Demo.lantern.id, 0.62), work("w1", .adding, on: Demo.editor.id, nil), asking, failed]
    }
    private static var changingInSteam: [ProgramView] {
        changed(Demo.steam(games: 3), Demo.program("steam-0", "")) { $0.notResponding = Demo.notResponding($0.name) }
    }

    private static func missing(_ files: [String], work: JobView? = nil) -> Library {
        var library = with(Demo.missingFiles(files))
        library.jobs = work.map { [$0] } ?? []
        return library
    }
    private static func with(_ problem: UiMessage) -> Library {
        Demo.library(changed(Demo.handful, Demo.rally) { $0.problem = problem })
    }
    private static var stuck: [ProgramView] {
        changed(opened(Demo.handful, .running, Demo.rally), Demo.rally) { $0.notResponding = Demo.notResponding($0.name) }
    }
    private static var withoutWindow: [ProgramView] {
        changed(opened(Demo.handful, .running, Demo.rally), Demo.rally) { $0.notResponding = Demo.withoutWindow($0.name) }
    }
    private static var newer: [ProgramView] { changed(Demo.handful, Demo.rally) { $0.problem = Demo.fromNewer($0.name) } }
    private static func earlier(_ notice: UiMessage) -> Library {
        Demo.library(changed(Demo.handful, Demo.rally) { $0.engineNotice = notice })
    }
    private static var emptyWindow: [ProgramView] {
        changed(opened(Demo.handful, .running, Demo.rally), Demo.rally) { $0.notResponding = Demo.mayShowNothing($0.name) }
    }
    private static var news: [ProgramView] {
        changed(opened(Demo.handful, .running, Demo.rally), Demo.rally) {
            $0.news = "\(Brand.name) changed the graphics setting so this game can start."
        }
    }
    private static var manyMore: [ProgramView] {
        Demo.handful + (1...12).map { number in
            var hidden = Demo.program("tool-\(number)", "Track Tool \(number)", bottle: Demo.rally.bottle)
            hidden.shown = false
            return hidden
        }
    }
    static var added: [ProgramView] {
        changed(Demo.handful, Demo.rally) {
            $0.additions = [
                AdditionView(id: "1", title: "fmod.dll", added: 1_798_170_000, files: 1),
                AdditionView(id: "2", title: "High Resolution Textures", added: 1_797_170_000, files: 120),
            ]
        }
    }

    // MARK: Steam

    private static func openingSteam(_ change: (inout ProgramView) -> Void) -> Library {
        Demo.library(changed(opened(Demo.steam(games: 3), .starting, Demo.steam), Demo.steam, change) + Demo.handful)
    }
    private static func stalled(_ name: String, _ stall: Demo.Stall) -> DemoState {
        DemoState(name: name, library: openingSteam { $0.notResponding = Demo.stalled($0.name, stall) }) { $0.showDetails(of: Demo.steam.id) }
    }

    private static let steam: [DemoState] = [
        DemoState(name: "library-steam-empty", library: Demo.library(Demo.steam(games: 0) + Demo.handful)),
        DemoState(
            name: "library-steam-3", library: Demo.library([Demo.lantern] + Demo.steam(games: 3) + [Demo.rally]),
            style: CaptureStyle(hovered: "steam-1")),
        DemoState(name: "library-steam-12", library: Demo.library(Demo.steam(games: 12, isRunning: true) + Demo.handful)),
        DemoState(name: "library-steam-open", library: Demo.library(Demo.steam(games: 12, isRunning: true) + Demo.handful)) {
            $0.expanded = ["bottle-steam"]
            $0.selection = "steam-6"
        },
    ]

    // MARK: Search

    private static let searches: [DemoState] = [
        DemoState(name: "search", library: Demo.library(many(100))) { $0.search = "moon" },
        DemoState(name: "search-details", library: Demo.library(many(100))) { $0.showDetails(of: "many-41") },
        DemoState(name: "search-none", library: Demo.library(many(100))) { $0.search = "abc" },
    ]

    // MARK: Details

    private static let details: [DemoState] = [
        DemoState(name: "inspector", library: Demo.library(detailed)) { $0.showDetails(of: Demo.editor.id) },
        DemoState(name: "inspector-nothing", library: Demo.library(Demo.handful)) {
            $0.selection = nil
            $0.showsDetails = true
        },
        DemoState(name: "inspector-plain", library: Demo.library(names)) { $0.showDetails(of: "longest") },
        DemoState(name: "inspector-running", library: Demo.library(waitingForRestart)) { $0.showDetails(of: Demo.lantern.id) },
        DemoState(name: "inspector-problem", library: Demo.library(running)) { $0.showDetails(of: Demo.tide.id) },
        DemoState(name: "inspector-steam", library: Demo.library(Demo.steam(games: 12, isRunning: true))) { $0.showDetails(of: Demo.steam.id) },
        DemoState(name: "inspector-steam-reopening", library: openingSteam { $0.reopening = true }) { $0.showDetails(of: Demo.steam.id) },
        stalled("inspector-steam-stalled", .afterReopening), stalled("inspector-steam-stalled-updating", .updating),
        DemoState(name: "inspector-game", library: Demo.library(Demo.steam(games: 3, isRunning: true))) { $0.showDetails(of: "steam-0") },
    ]

    private static var detailed: [ProgramView] {
        var hidden = Demo.program("editor-plugins", "Textsmith Plugin Manager", bottle: Demo.editor.bottle)
        hidden.shown = false
        return changed(Demo.handful, Demo.editor) {
            $0.bottlePrograms = 2
            $0.folders = [
                FolderView(letter: "M:", path: "/Users/you/Documents/Letters", writable: true),
                FolderView(letter: "N:", path: "/Users/you/Pictures", writable: false),
            ]
            $0.notice = "Checking for updates inside the program does not work here. https://example.com/updates"
        } + [hidden]
    }

    /// A folder was added while it runs.
    private static var waitingForRestart: [ProgramView] {
        changed(Demo.handful, Demo.lantern) {
            $0.state = .running
            $0.restartNeeded = true
            $0.settings.highResolution = true
            $0.folders = [FolderView(letter: "M:", path: "/Users/you/Documents/Letters to the Editor and Other People", writable: true)]
        }
    }
}
