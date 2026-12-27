import CoreBindings
import SwiftUI

/// What the window shows until there is a program: what can be added, in pictures. Before and while the app sets itself up and
/// after that it is the same panel. Only the strip at its foot changes, so nothing jumps.
struct AddPanel: View {
    enum Foot: Equatable {
        case welcome(download: UInt64, disk: UInt64)
        case settingUp(JobView)
        case failed(UiMessage, JobView.ID)
        case steam
    }

    let foot: Foot

    var body: some View {
        StillPage {
            // In a low window the pictures are smaller. A long message may still not fit below them.
            ViewThatFits(in: .vertical) {
                page(isLow: false)
                page(isLow: true)
                ScrollView { page(isLow: true) }.scrollBounceBehavior(.basedOnSize)
            }
            .frame(maxWidth: 600).padding(.horizontal, 24).padding(.bottom, 16)
        }
        .modifier(LibraryDrop(hasOutline: false))
    }

    private func page(isLow: Bool) -> some View {
        VStack(spacing: 0) {
            Text(Strings.Panel.title).font((isLow ? Font.title : .largeTitle).weight(.bold)).accessibilityAddTraits(.isHeader)
            DropArea(isMain: foot == .steam, isLow: isLow).padding(.top, isLow ? 14 : 22)
            Strip(foot: foot).padding(.top, 14)
        }
        .multilineTextAlignment(.center)
    }
}

/// The same pictures again, for somebody who has programs already.
struct WhatToAddSheet: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        SheetLayout(width: 560) {
            VStack(spacing: 14) {
                DropArea(isMain: false, isLow: false)
                Text("\(Strings.Panel.wholeFolderDetail) \(Strings.Panel.askDetail) \(Strings.Panel.copyDetail)")
                    .font(.callout).foregroundStyle(.quiet).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                if model.steam == nil { Strip(foot: .steam) }
            }
        } buttons: {
            ClosingDefaultButton(title: Strings.Common.done) { model.sheet = nil }
        }
        .modifier(LibraryDrop(hasOutline: false))
    }
}

private struct DropArea: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dropAction) private var dropAction
    @Environment(\.colorSchemeContrast) private var contrast
    /// Choosing a file is what to do next.
    let isMain: Bool
    let isLow: Bool

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 24, style: .continuous)
        let isTargeted = dropAction != nil
        VStack(spacing: 0) {
            Text(dropAction.map(Strings.Drop.words) ?? Strings.Panel.drop).font(.title2.weight(.semibold)).lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            HStack(alignment: .top, spacing: 8) {
                kind(.folder, Strings.Panel.folder, Strings.Panel.folderDetail)
                kind(.archive, Strings.Panel.archive, Strings.Panel.archiveDetail)
                kind(.installer, Strings.Panel.installer, Strings.Panel.installerDetail)
            }
            .padding(.top, isLow ? 10 : 18)
            // A row of their own, in the same columns: a title that takes two lines moves none of them.
            HStack(spacing: 8) {
                ForEach(AddKind.allCases, id: \.self) { choose($0).frame(maxWidth: .infinity) }
            }
            .controlSize(.large).buttonBorderShape(.capsule).padding(.top, isLow ? 10 : 18)
            // Whoever holds a file has no use for them now.
            .opacity(isTargeted ? 0.35 : 1)
            Text(Strings.Panel.stays).font(.callout).foregroundStyle(.quiet).padding(.top, isLow ? 4 : 8)
        }
        .padding(.vertical, isLow ? 14 : 24).padding(.horizontal, 16)
        .frame(maxWidth: .infinity)
        .background(.tint.opacity(isTargeted ? 0.14 : 0.06), in: shape)
        .overlay {
            if isTargeted {
                shape.strokeBorder(.tint, lineWidth: 3)
            } else {
                shape.strokeBorder(.tint.opacity(contrast == .increased ? 1 : 0.7), style: StrokeStyle(lineWidth: 1.5, dash: [8, 7]))
            }
        }
        .tint(dropAction?.isRefused == true ? .gray : nil)
        .animation(.smooth(duration: 0.25), value: isTargeted)
    }

    private func kind(_ kind: AddKind, _ title: String, _ detail: String) -> some View {
        VStack(spacing: 0) {
            AddPicture(kind: kind, size: isLow ? 56 : 92)
            Text(title).font(.headline).fixedSize(horizontal: false, vertical: true).padding(.top, 8)
            Text(detail).font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private func choose(_ kind: AddKind) -> some View {
        let button = AsyncButton(Strings.Panel.choose) { await model.chooseProgramsToAdd(kind) }
            .accessibilityLabel(Strings.Panel.chooseLabel(kind))
        if isMain {
            // Return can press only one of them: the folder, which works best.
            button.buttonStyle(.borderedProminent).keyboardShortcut(kind == .folder ? .defaultAction : nil)
        } else {
            button.buttonStyle(.bordered)
        }
    }
}

// MARK: The strip at the foot

/// What comes next, besides adding something: the set-up, and then Steam.
private struct Strip: View {
    @Environment(AppModel.self) private var model
    let foot: AddPanel.Foot

    var body: some View {
        VStack(spacing: 10) {
            content
                .multilineTextAlignment(.leading)
                .padding(12)
                .frame(maxWidth: .infinity, minHeight: 66)
                .background(.primary.opacity(0.045), in: .rect(cornerRadius: 18, style: .continuous))
            if case .welcome(let download, _) = foot, download > 0 {
                AsyncButton(Strings.Shell.useSavedCopy) { await model.setUpEngineFromFile() }.buttonStyle(.link).font(.callout)
            }
        }
    }

    @ViewBuilder private var content: some View {
        switch foot {
        case .welcome(let download, let disk):
            StripRow(
                symbol: "arrow.down", isBlue: true, title: Strings.Panel.setupTitle(hasDownload: download > 0),
                detail: comingNext ?? Strings.Panel.setupDetail(download: download, disk: disk)
            ) {
                AsyncButton(Strings.Shell.getStarted) { await model.setUpEngine() }.buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
            }
        case .settingUp(let job): SetupProgress(job: job, note: comingNext ?? Strings.Panel.alreadyDrop)
        case .failed(let message, let job): ProblemText(message: message, subject: .job(job)).buttonBorderShape(.capsule).padding(.horizontal, 4)
        case .steam:
            StripRow(symbol: "gamecontroller.fill", isBlue: false, title: Strings.Panel.steamTitle, detail: Strings.Panel.steamDetail) {
                AsyncButton(Strings.Common.addSteam) { await model.addSteam() }.buttonStyle(.bordered)
            }
        }
    }

    /// Something was dropped before it could be added.
    private var comingNext: String? { Strings.Panel.comingNext(model.waitingFiles.map { Format.fileName($0.path) }) }
}

private struct StripRow<Action: View>: View {
    let symbol: String
    let isBlue: Bool
    let title: String
    let detail: String
    @ViewBuilder let action: Action

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: symbol).font(.system(size: 19, weight: .semibold)).foregroundStyle(.white)
                .frame(width: 42, height: 42)
                .background(LinearGradient(colors: colours, startPoint: .top, endPoint: .bottom), in: .rect(cornerRadius: 10, style: .continuous))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.headline)
                Text(detail).font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
            action.buttonBorderShape(.capsule).controlSize(.large)
        }
    }

    private var colours: [Color] {
        isBlue
            ? [Color(red: 0.2, green: 0.55, blue: 0.98), Color(red: 0.05, green: 0.38, blue: 0.86)]
            : [Color(red: 0.23, green: 0.45, blue: 0.68), Color(red: 0.09, green: 0.19, blue: 0.31)]
    }
}

private struct SetupProgress: View {
    @Environment(AppModel.self) private var model
    let job: JobView
    let note: String

    var body: some View {
        let isCancelling = model.status(of: job) == .cancelling
        let step = isCancelling ? Strings.Add.cancelling : Strings.Shell.step(of: job)
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 5) {
                HStack {
                    Text(step).font(.headline.monospacedDigit()).lineLimit(1)
                    Spacer()
                    if !isCancelling {
                        Text(model.setupProgress.fraction, format: .percent.precision(.fractionLength(0)))
                            .font(.callout.monospacedDigit()).foregroundStyle(.quiet).accessibilityHidden(true)
                    }
                }
                ProgressBar(fraction: isCancelling ? nil : model.setupProgress.fraction, label: step)
                Text(note).font(.callout).foregroundStyle(.quiet).lineLimit(1).truncationMode(.middle)
            }
            AsyncButton(Strings.Common.cancel) { await model.cancel(job) }
                .buttonStyle(.bordered).buttonBorderShape(.capsule).controlSize(.large).keyboardShortcut(.cancelAction)
                .disabled(!job.canCancel || isCancelling)
        }
        .padding(.horizontal, 4)
    }
}
