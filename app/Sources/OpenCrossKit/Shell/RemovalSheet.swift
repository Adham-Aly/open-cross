import CoreBindings
import SwiftUI

/// Over the Settings window: what goes and what stays, then the removal itself, then the end.
struct RemovalSheet: View {
    @Environment(AppModel.self) private var model
    let removal: AppModel.Removal

    var body: some View {
        switch removal {
        case .measuring: RemovalWaiting(title: Strings.Removal.title, detail: Strings.Removal.measuring) { model.removal = nil }
        case .ready(let view, let hasChanged): Question(view: view, hasChanged: hasChanged)
        case .removing: RemovalWaiting(title: Strings.Removal.removing, detail: Strings.Removal.removingDetail)
        case .unfinished(let message, let filesToo):
            Page(title: message.title) {
                Text(message.body)
                if filesToo { Text(Strings.Removal.someMayBeGone) }
            } buttons: {
                // It may be only a document that cannot be deleted.
                if filesToo { AsyncButton(Strings.Removal.keepFiles) { await model.removeEverything(filesToo: false) } }
                AsyncButton(Strings.title(of: .retry)) { await model.removeEverything(filesToo: filesToo) }
                Button(Strings.Shell.quit) { model.quit() }.keyboardShortcut(.defaultAction)
            }
        case .done(let staying, let someWereDeleted):
            Page(title: Strings.Removal.doneTitle) {
                Text(Strings.Removal.doneDetail)
                if someWereDeleted { Text(Strings.Removal.someWereDeleted) }
                Text(Strings.Removal.permissions).font(.callout).foregroundStyle(.quiet)
                if !staying.isEmpty { ScrollingList { RemovalList(title: Strings.Removal.stays, items: staying, keepsFiles: true) } }
            } buttons: {
                Button(Strings.Shell.quit) { model.quit() }.keyboardShortcut(.defaultAction)
            }
        }
    }
}

private struct Question: View {
    @Environment(AppModel.self) private var model
    let view: RemovalView
    let hasChanged: Bool
    @State private var filesToo = false

    var body: some View {
        Page(title: Strings.Removal.title) {
            if hasChanged { Caution(text: Strings.Removal.changed) }
            Text(Strings.Delete.forGood).fontWeight(.medium)
            ScrollingList {
                RemovalList(title: Strings.Removal.goes, items: view.goes, keepsFiles: !filesToo)
                if !view.withFiles.isEmpty {
                    let files = view.withFiles.outOfTheData(of: view.goes)
                    RemovalList(title: filesToo ? Strings.Removal.goesToo : Strings.Removal.stays, items: files, keepsFiles: !filesToo)
                }
                if !view.stays.isEmpty { RemovalList(title: Strings.Removal.staysAnyway, items: view.stays, keepsFiles: !filesToo) }
            }
            if !view.withFiles.isEmpty {
                Tick(isOn: $filesToo, title: Strings.Removal.deleteFiles, detail: Strings.Removal.deleteFilesDetail(Format.bytes(view.withFilesBytes)))
            }
            HStack {
                Text(Strings.Delete.total)
                Spacer()
                Text(Format.bytes(view.goesBytes + (filesToo ? view.withFilesBytes : 0))).monospacedDigit()
            }
            .fontWeight(.semibold).accessibilityElement(children: .combine)
            if !view.running.isEmpty { Caution(text: Strings.Program.closedFirst(view.running)) }
        } buttons: {
            ClosingDefaultButton(title: Strings.Common.cancel) { model.removal = nil }
            DeleteButton(title: filesToo ? Strings.Removal.removeWithFiles : Strings.Removal.remove) {
                await model.removeEverything(filesToo: filesToo)
            }
        }
    }
}

/// As high as what is in it, up to a height that leaves the buttons on the screen.
private struct ScrollingList<Content: View>: View {
    @ViewBuilder let content: Content
    @State private var height: CGFloat = 0
    private static var limit: CGFloat { 330 }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) { content }
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
                .capturable()
        }
        .scrollBounceBehavior(.basedOnSize)
        .fadesWhereItGoesOn()
        .frame(height: min(height, Self.limit))
    }
}

/// What goes, or what stays: one line for each kind, and what is behind it on demand.
private struct RemovalList: View {
    let title: String
    let items: [RemovalItem]
    let keepsFiles: Bool

    var body: some View {
        WhatGoes(title: title) {
            ForEach(RemovalGroup.all(items)) { RemovalRow(group: $0, keepsFiles: keepsFiles) }
        }
    }
}

/// Everything of one kind. A Mac app that was moved is one like the others.
struct RemovalGroup: Identifiable, Equatable {
    let kind: RemovalKind
    let items: [RemovalItem]
    var id: RemovalKind { kind }

    /// In the order of the core.
    static func all(_ items: [RemovalItem]) -> [RemovalGroup] {
        func kind(_ item: RemovalItem) -> RemovalKind { item.kind == .movedLauncher ? .launchers : item.kind }
        var kinds: [RemovalKind] = []
        for item in items where !kinds.contains(kind(item)) { kinds.append(kind(item)) }
        return kinds.map { wanted in RemovalGroup(kind: wanted, items: items.filter { kind($0) == wanted }) }
    }

    /// One that has no name is one all the same.
    var count: Int { items.reduce(0) { $0 + Int(max($1.count, [.program, .unknown, .steamFolder].contains(kind) ? 1 : 0)) } }
    /// Nil when there is nothing to say.
    var size: String? {
        let known = items.compactMap(\.bytes)
        guard !known.isEmpty else { return nil }
        let size = Format.bytes(known.reduce(0, +))
        return known.count < items.count && kind != .launchers ? Strings.Removal.atLeast(size) : size
    }
    /// Those that a person can recognize, the largest first.
    var details: [RemovalItem] {
        let named = items.filter { [.program, .notKept, .files, .leftFiles, .unknown].contains(kind) || $0.path != nil }
        return named.sorted { ($0.bytes ?? 0) > ($1.bytes ?? 0) }
    }
    /// One place is said at once.
    var path: String? { items.count == 1 && items[0].names.isEmpty ? items[0].path : nil }
}

private struct RemovalRow: View {
    let group: RemovalGroup
    let keepsFiles: Bool
    @State private var isOpen = false

    var body: some View {
        let details = group.path == nil ? group.details : []
        let title = Strings.Removal.title(of: group.kind, group.count)
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: group.symbol).foregroundStyle(.secondary).frame(width: 18).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                if details.isEmpty {
                    line(title).accessibilityElement(children: .combine)
                } else {
                    Button { isOpen.toggle() } label: { line(title, hasMore: true).contentShape(.rect) }
                        .buttonStyle(.plain)
                        .accessibilityLabel([title, group.size].compactMap(\.self).joined(separator: ", "))
                        .accessibilityValue(isOpen ? Strings.Removal.isOpen : Strings.Removal.isClosed)
                }
                if let detail = Strings.Removal.detail(of: group.kind, keepsFiles: keepsFiles) {
                    Text(detail).font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
                }
                if let path = group.path { PathText(path: path).font(.callout).foregroundStyle(.quiet) }
                if isOpen {
                    VStack(alignment: .leading, spacing: 5) { ForEach(details, id: \.self) { RemovalEntry(item: $0, keepsFiles: keepsFiles) } }
                        .padding(.top, 4)
                }
            }
        }
    }

    private func line(_ title: String, hasMore: Bool = false) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 5) {
            Text(title).fixedSize(horizontal: false, vertical: true)
            if hasMore {
                Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).foregroundStyle(.secondary)
                    .rotationEffect(.degrees(isOpen ? 90 : 0))
            }
            Spacer(minLength: 12)
            if let size = group.size { Text(size).monospacedDigit().fixedSize() }
        }
    }
}

/// One program, file or folder of a group.
private struct RemovalEntry: View {
    let item: RemovalItem
    let keepsFiles: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline) {
                if let words { Text(words).lineLimit(2).truncationMode(.middle).help(words) } else if let path = item.path { PathText(path: path) }
                Spacer(minLength: 12)
                if let size { Text(size).monospacedDigit().fixedSize() }
            }
            .accessibilityElement(children: .combine)
            // Where a program is inside of our data tells nobody anything.
            if words != nil, item.kind != .program, item.kind != .notKept, let path = item.path { PathText(path: path).foregroundStyle(.quiet) }
            if item.kind == .files, item.path == nil, keepsFiles {
                Text(Strings.Removal.recovered(withOlder: item.withOlderSaves)).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
            }
        }
        .font(.callout)
    }

    /// The size of what is not ours is not measured.
    private var size: String? { item.bytes.map(Format.bytes) ?? (item.kind == .unknown ? nil : Strings.Removal.sizeNotKnown) }

    private var words: String? {
        if !item.names.isEmpty {
            let names = Strings.Common.list(item.names, upTo: 4)
            return item.kind == .notKept ? "\(names): \(Strings.Removal.files(item.count))" : names
        }
        return item.path == nil ? Strings.Removal.nameless : nil
    }
}

extension RemovalGroup {
    fileprivate var symbol: String {
        switch kind {
        case .program: "macwindow"
        case .engine: "shippingbox"
        case .launchers, .movedLauncher: "square.grid.2x2"
        case .olderSaves: "clock.arrow.circlepath"
        case .notKept: "doc.badge.ellipsis"
        case .settings: "gearshape"
        case .caches, .sharedCaches: "internaldrive"
        case .crashReports: "doc.text.magnifyingglass"
        case .files, .leftFiles: "folder"
        case .steamGames, .steamFolder: "gamecontroller"
        case .unknown: "questionmark.folder"
        }
    }
}

private struct RemovalWaiting: View {
    let title: String
    let detail: String
    /// Nil when there is no way back.
    var cancel: (@MainActor () -> Void)?

    var body: some View {
        Page(title: title) {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(detail).foregroundStyle(.quiet)
            }
        } buttons: {
            if let cancel { ClosingDefaultButton(title: Strings.Common.cancel, action: cancel) }
        }
    }
}

private struct Page<Content: View, Buttons: View>: View {
    let title: String
    @ViewBuilder let content: Content
    @ViewBuilder let buttons: Buttons

    var body: some View {
        SheetLayout(width: 480) {
            VStack(alignment: .leading, spacing: 14) {
                Text(title).font(.headline).accessibilityAddTraits(.isHeader)
                content
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
        } buttons: {
            buttons
        }
    }
}

/// One line however deep the folder is; the whole path is in the help tag.
struct PathText: View {
    let path: String

    var body: some View {
        Text((path as NSString).abbreviatingWithTildeInPath).lineLimit(1).truncationMode(.middle).help(path)
    }
}
