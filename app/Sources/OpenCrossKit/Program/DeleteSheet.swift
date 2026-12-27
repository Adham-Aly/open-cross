import CoreBindings
import SwiftUI

/// The one warning before a program and everything it saved is deleted for good. It says what goes, the saves first, and offers to
/// keep a copy of them. Return and Escape both leave everything as it is.
struct DeleteSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    let stage: AppModel.DeleteStage
    /// Nil while it is looked for. Nobody can agree to what is not on the screen.
    @State private var look: AppModel.DeleteLook?

    var body: some View {
        if stage == .deleting {
            ProgramSheet(program: program, title: Strings.Delete.deleting(program.name), width: 480) {
                Waiting(text: Strings.Delete.canTakeAMinute)
            } buttons: {
            }
        } else {
            question.task { look = await model.beforeDelete(program) }
        }
    }

    private func lookAgain() async {
        look = nil
        look = await model.beforeDelete(program)
    }

    private var offer: RemoveOffer? { if case .found(let offer)? = look { offer } else { nil } }

    /// How to keep the saves is told where there are any to keep.
    private var help: HelpTopic? {
        if program.isSteam { return .steamGames }
        return offer.map { $0.copyBytes > 0 } == true ? .delete : nil
    }

    private var question: some View {
        ProgramSheet(
            program: program, title: Strings.Delete.title(program.name), width: 480, help: help
        ) {
            Text(Strings.Delete.forGood).fontWeight(.medium)
            switch look {
            case .found(let offer):
                if !offer.unread.isEmpty { Unread(folders: offer.unread, lookAgain: lookAgain) }
                WhatGoes { rows(offer) }
                Text(Strings.Delete.stays(program)).font(.callout).foregroundStyle(.quiet)
            case .failed(let message):
                Caution(text: message.body.isEmpty ? message.title : "\(message.title). \(message.body)")
                AsyncButton(Strings.Delete.lookAgain) { await lookAgain() }
            case nil: Waiting(text: Strings.Delete.measuring)
            }
            ClosedFirst(program: program)
        } buttons: {
            ClosingDefaultButton(title: Strings.Common.cancel) { model.sheet = nil }
            DeleteButton(title: Strings.Delete.button(program, offer)) { await model.delete(program) }
                .disabled(offer == nil)
        }
    }

    @ViewBuilder private func rows(_ offer: RemoveOffer) -> some View {
        if let games = offer.games {
            WhatGoesRow(
                symbol: "gamecontroller", title: Strings.Delete.games(games.names.count), isMain: true, bytes: games.bytes
            ) {
                ForEach(games.folders, id: \.path) { GamesFolderText(folder: $0, isOnly: games.folders.count == 1, show: model.reveal) }
                if !games.names.isEmpty { GameNames(names: games.names) }
                if games.hasSaves {
                    Text(Strings.Delete.gamesHaveSaves).font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
                }
            }
            Divider()
        }
        saves(offer)
        if let documents = offer.documents, documents.count > 0 {
            let title = Strings.Delete.documents(documents.count)
            Divider()
            WhatGoesRow(
                symbol: "doc.on.doc", title: title, isMain: true, bytes: documents.bytes,
                detail: offer.savesBytes == 0 ? nil : Strings.Delete.documentsDetail(documents.count)
            ) {
                if offer.savesBytes == 0 { copyOfSaves(offer) }
                Button(Strings.Delete.showDocuments) { model.reveal(documents.path) }.buttonStyle(.link)
                    .accessibilityLabel("\(Strings.Delete.showDocuments), \(title)")
            }
        }
        Divider()
        WhatGoesRow(
            symbol: "macwindow", title: Strings.Delete.program(program), bytes: offer.programBytes,
            detail: offer.programs.isEmpty ? nil : Strings.Delete.alsoGoes(offer.programs))
        Divider()
        HStack {
            Text(Strings.Delete.total)
            Spacer()
            Text(Format.bytes(offer.totalBytes)).monospacedDigit()
        }
        .fontWeight(.semibold)
        .accessibilityElement(children: .combine)
    }

    private func saves(_ offer: RemoveOffer) -> some View {
        let isEmpty = offer.savesBytes == 0
        return WhatGoesRow(
            symbol: "arrow.counterclockwise.circle", title: Strings.Delete.saves(program), isMain: !isEmpty,
            bytes: isEmpty ? nil : offer.savesBytes,
            detail: isEmpty ? offer.leftOut.map(Strings.Delete.onlyLeftOut) ?? Strings.Delete.noSaves : nil
        ) {
            if !isEmpty {
                copyOfSaves(offer)
                if let leftOut = offer.leftOut {
                    Text(Strings.Delete.leftOut(leftOut)).font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
                }
                if offer.games?.hasSaves == true {
                    Text(Strings.Delete.copyLacks).font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    /// The way out, and where it has led.
    @ViewBuilder private func copyOfSaves(_ offer: RemoveOffer) -> some View {
        if case .asked(let copy?) = stage {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(.green).accessibilityHidden(true)
                    Text(Strings.Delete.copied(Format.fileName(copy))).lineLimit(1).truncationMode(.middle)
                    Button(Strings.Common.show) { model.reveal(copy) }.buttonStyle(.link)
                }
                Text(Strings.Delete.copiedDetail).font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true)
            }
        } else if offer.copyBytes > 0 {
            AsyncButton(Strings.Delete.saveCopy) { await model.copySaves(of: program) }.buttonStyle(.link)
        }
    }
}

/// Nobody presses it without reading it: it is red, says what it does and answers to no key.
struct DeleteButton: View {
    let title: String
    let action: @MainActor () async -> Void

    var body: some View {
        AsyncButton(title, role: .destructive, action: action).buttonStyle(.borderedProminent).tint(.red)
    }
}

/// All of Steam's games by name. Many scroll, instead of pushing the buttons off the screen.
private struct GameNames: View {
    let names: [String]
    private static let namesWithoutScrolling = 9

    var body: some View {
        if names.count > Self.namesWithoutScrolling {
            ScrollView { list.capturable() }
                .scrollBounceBehavior(.basedOnSize)
                .fadesWhereItGoesOn()
                .frame(height: 96)
        } else {
            list
        }
    }

    private var list: some View {
        Text(names.joined(separator: ", ")).font(.callout)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A folder of Steam's: where it is, and what in it does not go.
private struct GamesFolderText: View {
    let folder: GamesFolder
    /// The row says its size already.
    let isOnly: Bool
    let show: @MainActor (String) -> Void

    private var staysWhole: Bool { folder.away || folder.bytes == 0 && !folder.stays.isEmpty }

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(alignment: .firstTextBaseline) {
                PathText(path: folder.path)
                Spacer(minLength: 12)
                if !isOnly, !staysWhole { Text(Format.bytes(folder.bytes)).monospacedDigit().fixedSize() }
            }
            .foregroundStyle(.quiet)
            .accessibilityElement(children: .combine)
            if folder.away {
                Text(Strings.Delete.away)
            } else if !folder.stays.isEmpty {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(staysWhole ? Strings.Delete.nothingInItGoes : Strings.Delete.inItStays(folder.stays))
                    Button(Strings.Common.show) { show(folder.path) }.buttonStyle(.link)
                        .accessibilityLabel("\(Strings.Common.show) \(Format.fileName(folder.path))")
                }
            }
        }
        .font(.callout)
        .fixedSize(horizontal: false, vertical: true)
    }
}

/// The sizes are not all there is.
private struct Unread: View {
    let folders: [String]
    let lookAgain: @MainActor () async -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Caution(text: Strings.Delete.unread(folders.count))
            VStack(alignment: .leading, spacing: 2) {
                ForEach(folders.prefix(3), id: \.self) { PathText(path: $0).font(.callout).foregroundStyle(.quiet) }
                AsyncButton(Strings.Delete.lookAgain, action: lookAgain).buttonStyle(.link)
            }
            .padding(.leading, 24)
        }
    }
}

/// The list of a question before something is deleted: what goes, and how much it is.
struct WhatGoes<Content: View>: View {
    var title: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let title { Text(title).font(.callout.weight(.medium)).foregroundStyle(.quiet) }
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .background(.primary.opacity(0.045), in: .rect(cornerRadius: 12, style: .continuous))
    }
}

struct WhatGoesRow<More: View>: View {
    let symbol: String
    let title: String
    var isMain = false
    var bytes: UInt64?
    var detail: String?
    var path: String?
    @ViewBuilder let more: More

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: symbol).foregroundStyle(.secondary).frame(width: 18).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline) {
                    Text(title).fontWeight(isMain ? .semibold : .regular).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 12)
                    if let bytes { Text(Format.bytes(bytes)).monospacedDigit().fixedSize() }
                }
                .accessibilityElement(children: .combine)
                if let detail { Text(detail).font(.callout).foregroundStyle(.quiet).fixedSize(horizontal: false, vertical: true) }
                if let path { PathText(path: path).font(.callout).foregroundStyle(.quiet) }
                more
            }
        }
    }
}

extension WhatGoesRow where More == EmptyView {
    init(symbol: String, title: String, isMain: Bool = false, bytes: UInt64? = nil, detail: String? = nil, path: String? = nil) {
        self.init(symbol: symbol, title: title, isMain: isMain, bytes: bytes, detail: detail, path: path) { EmptyView() }
    }
}

struct Waiting: View {
    let text: String

    var body: some View {
        HStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Text(text).foregroundStyle(.quiet)
        }
    }
}

/// A folder of saves that somebody kept, dropped on the window or on the program they belong to.
struct SavesBackSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    let copy: SavesCopy

    var body: some View {
        ProgramSheet(program: program, title: Strings.Delete.backTitle(program.name)) {
            Text(Strings.Delete.backDetail(copy, on: Format.day(copy.made, now: model.today)))
            Text(Strings.Delete.backReplaces).foregroundStyle(.quiet)
            if !copy.programs.contains(program.id) { Caution(text: Strings.Delete.backFromAnother(copy.name)) }
            ClosedFirst(program: program)
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
            AsyncButton(Strings.Delete.bringBack) { await model.bringBack(copy, to: program) }.keyboardShortcut(.defaultAction)
        }
    }
}
