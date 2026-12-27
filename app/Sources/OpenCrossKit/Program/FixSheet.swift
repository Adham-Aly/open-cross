import CoreBindings
import SwiftUI

/// One fix at a time: offered, being applied, applied, or none left.
struct FixSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    let offer: FixOffer?
    let stage: AppModel.FixStage
    /// Undo All was pressed, and nothing has been tried since.
    @State private var isUndone = false

    private var current: ProgramView { model.program(program.id) ?? program }

    var body: some View {
        content.onChange(of: stage) {
            // The sheet stays open and turns into another one, which VoiceOver does not notice by itself.
            if stage == .applied { model.desktop.announce("\(Strings.Program.applied). \(appliedDetail)") }
        }
    }

    private var appliedDetail: String { current.isBusy ? Strings.Program.restartToTry : Strings.Program.tryItNow }

    @ViewBuilder private var content: some View {
        if let offer {
            switch stage {
            case .offered: offered(offer)
            case .applying(let job): applying(offer, job: job.flatMap(model.job))
            case .applied: applied
            }
        } else {
            noneLeft
        }
    }

    private func offered(_ offer: FixOffer) -> some View {
        ProgramSheet(program: program, title: Strings.Program.title(of: offer.title), help: .fix) {
            Text(offer.explanation)
            changed
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
            AsyncButton(Strings.Program.apply) { await model.apply(offer, to: program) }.keyboardShortcut(.defaultAction)
        }
    }

    /// Closing the sheet stops nothing. A component that is being installed also has its card.
    private func applying(_ offer: FixOffer, job: JobView?) -> some View {
        ProgramSheet(program: program, title: offer.title) {
            if let job {
                VStack(alignment: .leading, spacing: 2) {
                    Text(job.title).lineLimit(1).truncationMode(.middle)
                    ProgressBar(fraction: job.fraction, label: job.title)
                    Text(Strings.Program.progress(job)).font(.callout).foregroundStyle(.quiet).monospacedDigit()
                }
                Text(Strings.Program.goesOn).font(.callout).foregroundStyle(.quiet)
            } else {
                ProgressView { Text(Strings.Program.applying) }.progressViewStyle(.linear)
            }
        } buttons: {
            Button(Strings.Common.close, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
        }
    }

    private var applied: some View {
        let isOpen = current.isBusy
        return ProgramSheet(program: program, title: Strings.Program.applied) {
            Text(appliedDetail)
            if isOpen { ClosedFirst(program: program) }
        } buttons: {
            if isOpen {
                // Return must not press what loses work.
                ClosingDefaultButton(title: Strings.Common.done) { model.sheet = nil }
                AsyncButton(Strings.Common.restartNow, role: .destructive) {
                    model.sheet = nil
                    await model.restart(program)
                }
            } else {
                Button(Strings.Common.done, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
                AsyncButton(Strings.LibraryPage.title(of: .open, on: program)) {
                    model.sheet = nil
                    await model.open(program)
                }
                .keyboardShortcut(.defaultAction)
            }
        }
    }

    private var noneLeft: some View {
        let ways = current.ways
        return ProgramSheet(program: program, title: ways.isEmpty && current.fixes.isEmpty ? Strings.Program.noneLeft : Strings.Program.noFixLeft) {
            Text(
                ways.isEmpty
                    ? Strings.Program.noneLeftDetail(isUndone: current.fixes.isEmpty) : Strings.Program.otherWays(isUndone: current.fixes.isEmpty))
                .fixedSize(horizontal: false, vertical: true)
            if !ways.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(ways, id: \.self) { way in
                        AsyncButton(way == .addFile ? Strings.Model.addFile : Strings.title(of: way)) {
                            model.sheet = nil
                            await model.run(way, about: current)
                        }
                    }
                }
            }
            changed
        } buttons: {
            AsyncButton(Strings.title(of: .copyReport)) { await model.showReport(of: .program(program.id)) }
            ClosingDefaultButton(title: Strings.Common.done) { model.sheet = nil }
        }
    }

    @ViewBuilder private var changed: some View {
        if !current.fixes.isEmpty {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(Strings.Program.applied(current.fixes)).foregroundStyle(.quiet)
                Spacer(minLength: 0)
                AsyncButton(Strings.Program.undoAll) {
                    await model.undoFixes(of: program)
                    guard current.fixes.isEmpty else { return }
                    isUndone = true
                    model.desktop.announce(Strings.Program.undone)
                }
            }
            .font(.callout)
            .controlSize(.small)
        } else if isUndone {
            Label(Strings.Program.undone, systemImage: "checkmark").font(.callout).foregroundStyle(.quiet)
        }
    }
}
