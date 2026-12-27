import CoreBindings
import SwiftUI

/// The second line of a program: running, opening, trouble, or when it was last used.
struct StatusLine: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    /// Instead of the day it was last opened.
    var idle: String?
    /// Off where the notice itself is below.
    var hasNotice = true

    var body: some View {
        content.modifier(StatusText())
    }

    @ViewBuilder private var content: some View {
        let work = model.work(on: program)
        if model.isMoving(program) {
            StatusWords(Strings.Home.updating)
        } else if program.fixing {
            StatusWords(Strings.Home.fixing)
        } else if program.reopening {
            StatusWords(Strings.Home.reopening)
        } else if let work, work.phase.isActive {
            let status = model.status(of: work)
            StatusWords(Strings.Add.words(for: status, of: work), sign: status.needsAttention ? .warning : nil)
        } else if program.problem != nil || work != nil || program.isStalled {
            attention(Strings.Home.needsAttention)
        } else if program.isStuck {
            attention(Strings.Home.notResponding)
        } else {
            HStack(spacing: 5) {
                let done = model.justDone[program.id].map(Strings.Home.done)
                StatusWords(done ?? Strings.Home.status(of: program, idle: idle, now: model.today), sign: program.state == .running ? .running : nil)
                if hasNotice, let notice = program.news ?? program.notResponding?.title ?? program.engineNotice?.title ?? program.notice {
                    Button { model.showDetails(of: program.id) } label: {
                        Image(systemName: "info.circle").imageScale(.small).contentShape(.rect)
                    }
                    .buttonStyle(.plain).help(Notice(notice).words)
                }
            }
        }
    }
}

extension StatusLine {
    /// Leads to the details, which say what it is.
    private func attention(_ words: String) -> some View {
        Button { model.showDetails(of: program.id) } label: { StatusWords(words, sign: .warning) }.buttonStyle(.plain)
    }

    /// Whether there is more to say than the day it was last opened.
    @MainActor static func isNeeded(for program: ProgramView, in model: AppModel) -> Bool {
        model.isMoving(program) || program.state != .idle || program.problem != nil || program.news != nil || model.work(on: program) != nil || model.justDone[program.id] != nil
    }
}

/// Smaller before anything of it is missing.
struct StatusText: ViewModifier {
    func body(content: Content) -> some View {
        content.lineLimit(1).minimumScaleFactor(0.75).foregroundStyle(.quiet).contentTransition(.opacity)
    }
}

/// Never colour alone: the sign always has its word.
struct StatusWords: View {
    enum Sign { case running, warning }

    let words: String
    let sign: Sign?

    init(_ words: String, sign: Sign? = nil) {
        self.words = words
        self.sign = sign
    }

    var body: some View {
        HStack(spacing: 5) {
            switch sign {
            case .running: Circle().fill(.green).frame(width: 7, height: 7)
            case .warning: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange).imageScale(.small)
            case nil: EmptyView()
            }
            Text(words).monospacedDigit()
        }
    }
}

/// Open or Play; while it opens a spinner; while it runs Show, with Stop beside it.
struct ProgramButtons: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    var isProminent = false
    var size = CardButtonStyle.Size.regular
    /// On a card Stop appears with Show, so that a quick start does not flicker.
    var hasStopWhileOpening = false

    var body: some View {
        if model.isMoving(program) {
            BusySign().frame(width: size.width, height: size.height)
        } else if !program.fixing, let work = model.work(on: program), work.phase.isActive {
            JobButtons(job: work, isProminent: isProminent, size: size)
        } else {
            buttons
        }
    }

    private var buttons: some View {
        HStack(spacing: 6) {
            switch program.state {
            case .starting:
                if hasStopWhileOpening { stop }
                BusySign().frame(width: size.width, height: size.height)
            case .running:
                stop
                main(Strings.Home.show)
            case .idle where program.isFromNewer: main(Strings.Home.seeWhy)
            case .idle: main(Strings.LibraryPage.title(of: .open, on: program))
            }
        }
    }

    @ViewBuilder private var stop: some View {
        // Nothing can stop one game of Steam alone.
        if !program.isSteamGame {
            let title = Strings.LibraryPage.title(of: .stop, on: program)
            AsyncButton(action: { await model.run(.stop, on: program) }) { Label(title, systemImage: "stop.fill") }
                .buttonStyle(RoundButtonStyle(size: size.height)).help(title)
        }
    }

    private func main(_ title: String) -> some View {
        AsyncButton(title) { await model.press(.program(program)) }.buttonStyle(CardButtonStyle(isProminent: isProminent, size: size))
    }
}

/// How far a job is, or what it needs.
struct JobButtons: View {
    @Environment(AppModel.self) private var model
    let job: JobView
    let isProminent: Bool
    var size = CardButtonStyle.Size.regular

    var body: some View {
        switch model.status(of: job) {
        case .queued, .working: cancel
        case .asking: main(job.needsPassword ? Strings.Home.enterPassword : Strings.Home.choose, isProminent: true)
        case .quiet, .failed: main(Strings.Home.seeWhy, isProminent: isProminent)
        case .cancelling: BusySign().frame(width: size.height, height: size.height)
        }
    }

    private var cancel: some View {
        AsyncButton(action: { await model.cancel(job) }) {
            let status = model.status(of: job)
            ProgressRing(fraction: status.fraction, isStarted: status != .queued, hasStop: job.canCancel)
                .scaleEffect(size.height / ProgressRing.size).frame(width: size.height, height: size.height)
        }
        .buttonStyle(.plain).disabled(!job.canCancel).help(job.canCancel ? Strings.Common.cancel : "")
        .accessibilityLabel(Strings.Common.cancel)
    }

    private func main(_ title: String, isProminent: Bool) -> some View {
        Button(title) { Task { await model.press(.job(job)) } }.buttonStyle(CardButtonStyle(isProminent: isProminent, size: size))
    }
}

/// Right click, and the button with three dots.
struct ProgramMenu: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView

    private static let groups: [[ProgramCommand]] = [
        [.open, .stop, .openFile], [.showFiles, .tryFix], [.rename, .addTo, .undoInstall, .earlierSaves, .advanced, .hide], [.delete],
    ]

    var body: some View {
        Button(Strings.Common.showDetails) { model.showDetails(of: program.id) }
        // Sections would put two lines between them.
        ForEach(Self.groups.map { $0.filter { model.canRun($0, on: program) } }.filter { !$0.isEmpty }, id: \.self) { group in
            Divider()
            ForEach(group, id: \.self) { command in
                Button(Strings.LibraryPage.title(of: command, on: program), role: command == .delete ? .destructive : nil) {
                    Task { await model.run(command, on: program) }
                }
            }
        }
    }
}

struct JobMenu: View {
    @Environment(AppModel.self) private var model
    let job: JobView

    var body: some View {
        Button(Strings.Common.showDetails) { model.showDetails(of: job.id) }
        if job.needsAnswer {
            Button(job.needsPassword ? Strings.Home.enterPassword : Strings.title(of: .chooseProgram)) { model.attend(to: job) }
        }
        if job.phase.isActive {
            Button(Strings.Common.cancel) { Task { await model.cancel(job) } }.disabled(!job.canCancel || job.cancelling)
        } else {
            Button(Strings.title(of: .dismiss)) { Task { await model.dismiss(job) } }
        }
    }
}
