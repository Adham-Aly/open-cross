import CoreBindings

extension ProgramView: Identifiable {}
extension JobView: Identifiable {}
extension BottleChoice: Identifiable {}
extension FixOffer: Identifiable {}
extension AdditionView: Identifiable {}
extension FolderView: Identifiable { public var id: String { letter } }
extension SetupFile: Identifiable { public var id: String { path } }
extension FoundProgram: Identifiable { public var id: String { path } }

extension Library {
    static let nothing = Library(engine: .missing(downloadBytes: 0, diskBytes: 0), programs: [], jobs: [])

    var isEngineReady: Bool {
        if case .ready = engine { true } else { false }
    }
}

extension EarlierSaves: Identifiable {}

extension [EarlierSaves] {
    /// The newest, unless the program has got its present saves from that one: after a bringing back this is the way to the saves before.
    var suggested: EarlierSaves? { first { !$0.broughtBack } ?? first }
}

extension ProgramView {
    /// Has a session, or is about to: Stop applies and changes wait for the next start.
    var isBusy: Bool { state != .idle }
    var isSteamGame: Bool { steamApp != nil }
    func isStarted(by file: FoundProgram) -> Bool { mainFile == file.path }
}

extension Offer {
    /// There is one way to go on with it and nothing to warn about.
    var isPlain: Bool { action != .addSteam && !blocked && steam == nil && missing.isEmpty && notice == nil && suggestedBottle == nil }
}

extension JobPhase {
    var isActive: Bool {
        switch self {
        case .waiting, .downloading, .preparing, .installing, .finishing: true
        case .done, .failed, .cancelled: false
        }
    }
}

extension JobView {
    /// The job stands still until the user has answered: which file starts the program, where it belongs, or a password.
    var needsAnswer: Bool { phase.isActive && (!choices.isEmpty || question != nil) }
    var needsPassword: Bool { if case .password? = question { phase.isActive } else { false } }
    /// Running ones and failed ones. A finished job has become its program. What could not be added to a program is no fault of the
    /// program: an alert says so, and the card stays as it was.
    var hasCard: Bool { kind != .setup && (phase.isActive || phase == .failed && kind != .addition) }
    /// A newer engine for the programs that are there. Nobody asked for it, and nobody waits for it.
    var isEngineUpdate: Bool { kind == .setup && work == .updating }
    /// The program had these files, keeps its own, or has no use for them.
    var changedNothing: Bool {
        phase == .done && added.isEmpty && ["nothing-new", "nothing-for-it", "kept-its-own"].contains(message?.code)
    }
}

extension ProgramView {
    /// Its folder comes from a Mac with a newer system. It stays as it is until this Mac is as new.
    var isFromNewer: Bool { problem?.code == "from-newer" }
    /// It broke down and only its process is left.
    var isStuck: Bool { notResponding?.code == "not-responding" }
    /// It opens and opens. The person decides whether to wait.
    var isStalled: Bool { notResponding?.code == "start-stalled" }
    /// Nobody can tell whether it draws. A question, no fault.
    var mayShowNothing: Bool { notResponding?.code == "no-picture" }
    /// Its window was closed, and it goes on. That may be on purpose.
    var isWithoutWindow: Bool { notResponding?.code == "open-without-window" }
}

extension SettingsView {
    /// What "Restore Defaults" goes back to.
    static let defaults = SettingsView(
        graphics: "automatic", maths: "automatic", hideDirect3d12: false, appleOpengl: false, oldProgramMode: false,
        performanceOverlay: false, arguments: "", environment: [], highResolution: false, fastSync: true, language: ""
    )
}

extension UiMessage {
    /// Of a failed start: no second try can change that.
    var isAboutTheMac: Bool { ["mac-too-old", "mac-unsuitable", "not-apple-silicon"].contains(code) }

    init(_ error: any Error) {
        if case CoreError.Failed(let message)? = error as? CoreError {
            self = message
        } else {
            // Only a fault in the bridge itself ends up here; every error of the core carries its own words.
            self.init(
                code: "internal", title: Strings.Common.somethingWentWrong, body: error.localizedDescription,
                actions: [.dismiss], detail: String(reflecting: error), logPath: nil)
        }
    }
}
