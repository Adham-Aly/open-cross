import CoreBindings
import SwiftUI

/// The home screen: cards, toolbar and the details of what is selected.
struct LibraryPage: View {
    @Environment(AppModel.self) private var model
    @State private var isNarrow = false

    var body: some View {
        @Bindable var model = model
        HomeGrid()
            .modifier(NoteAtFoot())
            .toolbar {
                Menu(Strings.Shell.add, systemImage: "plus") { AddChoices(model: model) }
                    .menuStyle(.button).menuIndicator(.hidden)
                    .modifier(ProminentInToolbar(hasTitle: !isNarrow))
                    .help(Strings.Home.addTitle)
            }
            .modifier(LibrarySearch())
            .onGeometryChange(for: Bool.self) { $0.size.width < 380 } action: { isNarrow = $0 }
            .inspector(isPresented: $model.showsDetails) {
                Inspector()
                    // In the smallest window more would leave no room for the title and Add.
                    .inspectorColumnWidth(min: 260, ideal: 260, max: 400)
                    .toolbar {
                        // They are opened from a card, so there is a button for closing them only.
                        if model.showsDetails {
                            Spacer()
                            Button(Strings.Shell.hideDetails, systemImage: "sidebar.trailing") { model.showsDetails = false }
                                .help(Strings.Shell.hideDetails)
                        }
                    }
            }
    }
}

/// The page ends above it, as it otherwise does at the edge of the window. Every text in it needs a limit of lines: while the
/// window gets its size it is very narrow for a moment, and a high foot would push the cards out of sight.
struct NoteAtFoot: ViewModifier {
    @Environment(AppModel.self) private var model

    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                if let job = model.engineUpdate { EngineUpdateBar(job: job) }
                if let note = model.note { NoteBar(note: note) }
                NewVersionBar()
            }
        }
    }
}

/// After macOS or this app was updated. Nothing has to be done, and the programs open as before.
private struct EngineUpdateBar: View {
    @Environment(AppModel.self) private var model
    let job: JobView

    var body: some View {
        VStack(spacing: 0) {
            Divider()
            HStack(alignment: job.phase.isActive ? .center : .firstTextBaseline, spacing: 10) {
                if job.phase.isActive { progress } else if let message = job.message { failure(message) }
            }
            .padding(.horizontal, 20).padding(.vertical, 10)
        }
        .background(Color(nsColor: .windowBackgroundColor))
    }

    @ViewBuilder private var progress: some View {
        let fraction = model.setupProgress.fraction, isCancelling = model.status(of: job) == .cancelling
        Image(systemName: "arrow.triangle.2.circlepath").foregroundStyle(.secondary).accessibilityHidden(true)
        VStack(alignment: .leading, spacing: 1) {
            Text(Strings.Shell.updating).lineLimit(2)
            Text(Strings.Shell.updatingDetail).font(.callout).foregroundStyle(.quiet).lineLimit(2)
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
        ProgressBar(fraction: isCancelling ? nil : fraction, label: Strings.Shell.updating).frame(width: 110)
        Text(fraction, format: .percent.precision(.fractionLength(0))).font(.callout.monospacedDigit()).foregroundStyle(.quiet)
            .frame(width: 38, alignment: .trailing).accessibilityHidden(true)
        AsyncButton(action: { await model.cancel(job) }) {
            Label(Strings.Common.cancel, systemImage: "xmark.circle.fill").labelStyle(.iconOnly).foregroundStyle(.secondary)
        }
        .buttonStyle(.borderless).help(Strings.Common.cancel).disabled(!job.canCancel || isCancelling)
    }

    @ViewBuilder private func failure(_ message: UiMessage) -> some View {
        Image(systemName: "info.circle").foregroundStyle(.secondary).accessibilityHidden(true)
        VStack(alignment: .leading, spacing: 4) {
            Text(Strings.Shell.updateFailed(message)).lineLimit(3).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 14) {
                ForEach(model.buttons(for: canRetry(message), about: .job(job.id)).filter { $0.action != .dismiss }) { button in
                    AsyncButton(button.title) { await model.run(button.action, of: message, about: .job(job.id)) }
                }
            }
            .buttonStyle(.link)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        AsyncButton(action: { await model.dismiss(job) }) {
            Label(Strings.LibraryPage.closeMessage, systemImage: "xmark").labelStyle(.iconOnly).imageScale(.small)
        }
        .buttonStyle(.borderless).help(Strings.LibraryPage.closeMessage)
    }

    /// Otherwise the update would come only with the next start of the app. Not every failure names it.
    private func canRetry(_ message: UiMessage) -> UiMessage {
        guard !message.actions.contains(.retry) else { return message }
        var message = message
        message.actions.insert(.retry, at: 0)
        return message
    }
}

/// Something that is said once.
private struct NoteBar: View {
    @Environment(AppModel.self) private var model
    let note: AppModel.Note

    var body: some View {
        let changedNothing = note.job != nil
        VStack(spacing: 0) {
            Divider()
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(systemName: changedNothing ? "info.circle" : "checkmark.circle.fill")
                    .foregroundStyle(changedNothing ? Color.secondary : .green).accessibilityHidden(true)
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: 14) { content(lines: 1) }
                    VStack(alignment: .leading, spacing: 4) { content(lines: 3) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Button { model.note = nil } label: {
                    Label(Strings.LibraryPage.closeMessage, systemImage: "xmark").labelStyle(.iconOnly).imageScale(.small)
                }
                .buttonStyle(.borderless).help(Strings.LibraryPage.closeMessage)
            }
            .padding(.horizontal, 20).padding(.vertical, 10)
        }
        .background(Color(nsColor: .windowBackgroundColor))
        // While the window is behind others, nobody can read it.
        .task(id: Reading(note: note, isInFront: model.isInFront)) {
            guard !changedNothing, model.isInFront, (try? await Task.sleep(for: model.noteStays)) != nil else { return }
            model.note = nil
        }
    }

    private struct Reading: Equatable {
        let note: AppModel.Note
        let isInFront: Bool
    }

    @ViewBuilder private func content(lines: Int) -> some View {
        Text(note.text).lineLimit(lines).fixedSize(horizontal: lines == 1, vertical: true)
        if let job = note.job {
            HStack(spacing: 14) {
                if !note.files.isEmpty { Button(Strings.Add.asNewProgram) { model.addAsProgram(note) } }
                AsyncButton(Strings.title(of: .copyReport)) { await model.showReport(of: .job(job)) }
            }
            .buttonStyle(.link)
        }
    }
}

/// The search field appears once the cards are too many to take in at a glance.
private struct LibrarySearch: ViewModifier {
    @Environment(AppModel.self) private var model
    @FocusState private var isFocused: Bool

    func body(content: Content) -> some View {
        @Bindable var model = model
        if model.showsSearch {
            content.searchable(text: $model.search)
                .searchFocused($isFocused)
                .onSubmit(of: .search) { if let found = model.selection { Task { await model.press(found) } } }
                .onChange(of: model.isSearching) { if $1 { isFocused = true } }
                .onChange(of: isFocused) { model.isSearching = $1 }
        } else {
            content
        }
    }
}
