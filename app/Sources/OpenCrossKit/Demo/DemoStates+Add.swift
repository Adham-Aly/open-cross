import CoreBindings

extension DemoState {
    static let add: [DemoState] = sheets + jobStates + failures

    // MARK: Sheets

    private static let longName = "The Complete and Remastered Collection of the Long Road to the Northern Lighthouse Deluxe Edition"

    private static let sheets: [DemoState] = [
        DemoState(name: "add-checking") { $0.sheet = .checking(file: "/Users/you/Downloads/Game.iso") },
        DemoState(name: "add-unreadable") {
            $0.sheet = .unreadable(file: "/Users/you/Downloads/Holiday.jpg", Demo.notAWindowsFile)
        },
        DemoState(name: "add-unreadable-retry") {
            $0.sheet = .unreadable(file: "/Users/you/Downloads/Game.zip", Demo.diskFull)
        },
        offer("add-install", Demo.offer("7-Zip", .install, icon: .archive)),
        offer("add-update", Demo.offer("Notepad++", .install, icon: .editor, size: 6_400_000)) {
            $0.bottles = [Demo.notepad, Demo.sevenZip].map { BottleChoice(id: $0.bottle, name: $0.name) }
            $0.suggestedBottle = Demo.notepad.bottle
        },
        offer("add-visible", Demo.offer("Old Label Printer", .install, size: 14_000_000)) { $0.silent = false },
        offer("add-program", Demo.offer("PuTTY", .open, icon: .pixel)),
        offer("add-open", Demo.offer("Game", .open, icon: .tide)) { $0.copiesFolder = "“Game” (1.2\u{A0}GB)" },
        offer("add-steam", Demo.offer("Steam", .addSteam, icon: .store, size: 2_300_000)) { $0.silent = true },
        offer("add-notice", Demo.offer("Audacity", .install, icon: .audio, size: 16_000_000)) {
            $0.notice = "Recording needs the microphone. macOS asks for it the first time."
        },
        offer("add-blocked", Demo.offer("Arena Online", .install, icon: .tide, size: 48_000_000)) {
            $0.blocked = true
            $0.notice = "This game’s anti-cheat needs a Windows driver, so it does not start here."
        },
        offer("add-needs-steam", Demo.offer("Low Orbit", .open, icon: .planet)) {
            $0.copiesFolder = "“Low Orbit” (1.2\u{A0}GB)"
            $0.steam = Demo.needsSteam(.add)
        },
        offer("add-long", Demo.offer(longName, .install)) {
            $0.bottles = [BottleChoice(id: "long", name: longName)]
            $0.suggestedBottle = "long"
            $0.copiesFolder = "“\(longName) with All Additional Content and Soundtrack” (86\u{A0}GB)"
        },
        offer("add-lone", Demo.offer("Ember Rally", .open, icon: .rally)) { $0.missing = ["UnityPlayer.dll", "Rally_Data"] },
        offer("add-incomplete", Demo.offer("Ember Rally", .open, icon: .rally)) {
            $0.path = "/Users/you/Downloads/Ember Rally"
            $0.copiesFolder = "“Ember Rally” (1.2\u{A0}GB)"
            $0.missing = ["rally_core.dll"]
        },
        DemoState(name: "add-mac-app") { $0.sheet = .unreadable(file: "/Users/you/Downloads/Ember Rally.dmg", Demo.macApp) },
        DemoState(name: "what-to-add", library: Demo.library(Demo.handful)) { $0.sheet = .whatToAdd },
        DemoState(name: "belongs") { $0.sheet = dropped("Tools") },
        DemoState(name: "belongs-new") { $0.sheet = dropped("Tidefall.zip", isNew: true) },
        DemoState(name: "password", library: Demo.library(jobs: [locked(wrong: false)])) { $0.sheet = .password(locked(wrong: false)) },
        DemoState(name: "password-wrong", library: Demo.library(jobs: [locked(wrong: true)])) { $0.sheet = .password(locked(wrong: true)) },
        DemoState(name: "components", library: Demo.library(Demo.handful)) { $0.sheet = .components(components(neededBy: [Demo.rally])) },
        DemoState(name: "components-nobody", library: Demo.library(Demo.handful)) { $0.sheet = .components(components(neededBy: [])) },
        DemoState(name: "choose", library: Demo.library(jobs: [undecided()])) { $0.sheet = .choose(undecided()) },
        DemoState(name: "choose-one", library: Demo.library(jobs: [onlyOne])) { $0.sheet = .choose(onlyOne) },
        DemoState(name: "choose-many", library: Demo.library(jobs: [bigFolder])) { $0.sheet = .choose(bigFolder) },
        DemoState(name: "setup-files", library: Demo.library(Demo.handful)) { $0.sheet = .setupFiles(Demo.rally, Array(Demo.setupFiles.prefix(3))) },
        DemoState(name: "setup-files-many", library: Demo.library(Demo.handful)) { $0.sheet = .setupFiles(Demo.rally, Demo.manySetupFiles) },
        DemoState(name: "access") { $0.sheet = .access(Demo.notepad, file: "/Users/you/Documents/Letters/letter.txt") },
        DemoState(name: "access-running", library: Demo.library([running])) {
            $0.sheet = .access(running, file: "/Users/you/Documents/Letters/letter.txt")
        },
        DemoState(name: "access-running-both", library: Demo.library([running, sibling])) {
            $0.sheet = .access(running, file: "/Users/you/Documents/Letters/letter.txt")
        },
    ]

    private static func offer(_ name: String, _ offer: Offer, _ change: (inout Offer) -> Void = { _ in }) -> DemoState {
        var offer = offer
        change(&offer)
        return DemoState(name: name) { [offer] in $0.sheet = .add(offer) }
    }

    private static func dropped(_ name: String, isNew: Bool = false) -> AppModel.Sheet {
        .belongs(.init(program: Demo.rally, name: name, source: .files(["/d/\(name)"]), isNew: isNew))
    }

    private static func locked(wrong: Bool) -> JobView {
        var job = Demo.job("job-locked", "Ember Rally", .preparing)
        job.question = .password(archive: "Ember Rally.rar", wrong: wrong)
        return job
    }

    private static func components(neededBy programs: [ProgramView]) -> Offer {
        var offer = Demo.offer("_CommonRedist", .install)
        offer.path = "/Users/you/Downloads/_CommonRedist"
        offer.componentsOnly = true
        offer.bottles = Demo.handful.map { BottleChoice(id: $0.bottle, name: $0.name) }
        offer.neededBy = programs.map(\.id)
        return offer
    }

    private static var bigFolder: JobView {
        var job = undecided()
        (job.title, job.choices) = ("Ember Rally", Demo.manyFiles)
        return job
    }

    private static func undecided() -> JobView {
        var job = Demo.job("job-asking", "Tidefall", .preparing)
        job.choices = Demo.choices
        return job
    }

    /// One that is likely, and helpers.
    private static var onlyOne: JobView {
        var job = undecided()
        job.choices = Demo.choices.filter(\.isBest) + Demo.choices.filter { !$0.isLikely && !$0.isBest }
        return job
    }

    private static var running: ProgramView {
        var program = Demo.notepad
        program.state = .running
        return program
    }

    private static var sibling: ProgramView { Demo.program("editor-tools", "Editor Tools", bottle: Demo.notepad.bottle, state: .running) }

    // MARK: Jobs

    private static let jobStates: [DemoState] = [
        DemoState(
            name: "jobs",
            library: Demo.library(
                [Demo.notepad],
                jobs: [
                    Demo.job("job-installing", "Paint", .installing, icon: .copper),
                    Demo.job("job-downloading", "Video Player", .downloading, icon: .moth, fraction: 0.2, detail: "9 of 44\u{A0}MB"),
                    Demo.job("job-preparing", "Label Printer", .preparing, fraction: 0.75, detail: "Copying"),
                    Demo.job("job-finishing", "7-Zip", .finishing, icon: .archive),
                    Demo.job("job-waiting", longName, .waiting, icon: .store),
                    quiet, undecided(),
                    Demo.job("job-failed", "PuTTY", .failed, icon: .pixel, message: Demo.installerFailed("PuTTY")),
                ])
        ) {
            $0.selection = "job-installing"
        },
        details("job-downloading", Demo.job("j", "Video Player", .downloading, icon: .moth, fraction: 0.2, detail: "9 of 44\u{A0}MB")),
        details("job-preparing", Demo.job("j", "Game", .preparing, fraction: 0.75, detail: "Copying")),
        details("job-installing", Demo.job("j", "7-Zip", .installing, icon: .archive, detail: "Installing")),
        details("job-installer-visible", Demo.job("j", longName, .installing, icon: .tide)) { $0.installerVisible = true },
        details("job-finishing", Demo.job("j", "7-Zip", .finishing, icon: .archive)) { $0.canCancel = false },
        details("job-waiting", Demo.job("j", "Old Game", .waiting)),
        details("job-quiet", quiet),
        details("job-asking", undecided()),
        details("job-locked", locked(wrong: false)),
        details("job-component", Demo.job("j", "DirectX", .downloading, kind: .component, fraction: 0.4, detail: "38 of 96\u{A0}MB")) {
            $0.program = Demo.notepad.id
        },
        details("job-cancelling", Demo.job("j", "Paint", .installing, icon: .copper)) {
            $0.cancelling = true
            $0.canCancel = false
        },
    ]

    private static var quiet: JobView {
        var job = Demo.job("job-quiet", "Audacity", .installing, icon: .audio)
        job.quietMinutes = 12
        return job
    }

    private static func details(_ name: String, _ job: JobView, _ change: (inout JobView) -> Void = { _ in }) -> DemoState {
        var job = job
        change(&job)
        return DemoState(name: name, library: Demo.library(jobs: [job])) { [job] in
            $0.selection = job.id
            $0.showsDetails = true
        }
    }

    // MARK: Everything an installation can fail with

    private static let failures = Demo.jobFailures.map { message in
        details(
            message.code == "installer-failed" ? "job-failed" : "job-failed-\(message.code)",
            Demo.job("j", "Paint", .failed, icon: .copper, message: message))
    }
}

extension Demo {
    static let notAWindowsFile = message(
        "not-a-windows-file", "OpenCross can’t use this file", "Add a game or app: its whole folder, an archive or an installer.", [.chooseFile, .dismiss])
    static let macApp = message("mac-app", "This is for the Mac already", "Open it from Finder. It does not need OpenCross.", [.dismiss])
    static let diskFull = message(
        "disk-full", "There is not enough space", "Paint needs about 2.4\u{A0}GB. 1.1\u{A0}GB is free. Free up some space, then try again.", [.retry])

    /// The words of the core for each way an installation can end badly.
    static let jobFailures: [UiMessage] = [
        installerFailed("Paint"), notAWindowsFile, diskFull,
        message(
            "install-not-saved", "Paint was not installed",
            "Its installer finished, but not everything it had set up was saved. So all of it was taken back, and nothing was changed. "
                + "Restart your Mac, then try again.", [.retry, .copyReport, .showLog]),
        message("not-found", "Paint is no longer there", "It may have been moved or deleted.", [.removeProgram, .dismiss]),
        message(
            "unsupported-store-package", "Windows Store packages do not work here",
            "Look for a normal installer, usually an .exe or .msi file.", [.dismiss]),
        message("unsupported16-bit", "This program is too old", "It was made for 16-bit Windows, which does not run here.", [.dismiss]),
        message(
            "unsupported-arm32", "This program does not work here", "It was made for an old kind of Windows phone or tablet.",
            [.dismiss]),
        message(
            "unsafe-archive", "“Ember Rally.zip” was not opened",
            "It is built in a way that could damage other files. Download it again from its publisher.", [.dismiss]),
        message(
            "archive-part-missing", "A part of this archive is missing",
            "“Ember Rally.part2.rar” is not there. Put all parts into the same folder, then try again.", [.retry, .dismiss]),
        message("archive-unreadable", "“Ember Rally.zip” is damaged", "Download it again, then add the new file.", [.dismiss]),
        message(
            "folder-too-big", "This folder was not copied",
            "It is too big or holds other things as well. Choose the program inside it, or a smaller folder.", [.dismiss]),
        message(
            "disc-unreadable", "“Ember Rally.iso” could not be read", "It may be damaged or incomplete. Download or copy it again.",
            [.dismiss]),
        message("installer-cancelled", "Installation canceled", "Nothing was changed.", [.retry, .dismiss]),
        message(
            "nothing-installed", "Nothing new was found", "The installer finished, but no new program appeared.",
            [.chooseProgram, .showInstaller, .removeProgram]),
        message(
            "needs-driver", "This needs a Windows driver", "Windows drivers cannot run on a Mac, so parts of it will not work.",
            [.dismiss]),
        message(
            "download-failed", "Paint could not be downloaded", "Check your internet connection, or choose the file yourself.",
            [.retry, .useLocalFile]),
        message(
            "hash-mismatch", "The download of Paint has changed", "Its publisher may have replaced it. It was not used.",
            [.useLocalFile, .dismiss]),
        message("bottle-busy", "Paint is running", "It has to stop first. Unsaved work in it will be lost.", [.stopAndContinue, .dismiss]),
        message("bottle-changing", "Paint is being changed", "Wait until the installation is finished, then open it again.", [.dismiss]),
        message("did-not-stop", "Paint could not be stopped", "Restart your Mac, then try again.", [.retry, .dismiss]),
        message(
            "engine-blocked", "macOS stopped the Windows engine",
            "macOS no longer accepts this engine. Programs cannot run until a newer engine is available.", [.showLog, .dismiss]),
        message(
            "sandbox-failed", "Paint was not started",
            "The protection around it could not be turned on, so it was not run. Restart your Mac, then try again.",
            [.showLog, .dismiss]),
        message(
            "bad-data", "One of OpenCross’s files is damaged",
            "It could not be read. Your programs’ own files are not affected.", [.showLog, .dismiss]),
        message("internal", "Something went wrong", "Try again. If it happens again, copy the report.", [.showLog, .copyReport, .dismiss]),
    ]
}
