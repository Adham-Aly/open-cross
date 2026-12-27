import CoreBindings
import SwiftUI

/// "Install “7-Zip”?" The one question asked before anything runs.
struct AddSheet: View {
    @Environment(AppModel.self) private var model
    let offer: Offer
    /// Where it goes: an existing program, or nil for a new one.
    @State private var bottle: String?
    @State private var showInstaller = false

    init(offer: Offer) {
        self.offer = offer
        _bottle = State(initialValue: offer.suggested?.id)
    }

    var body: some View {
        SheetLayout {
            SheetHeader(title: Strings.Add.title(for: offer), detail: Strings.Add.detail(for: offer)) {
                ProgramIcon(source: .data(offer.iconPng), size: 64)
            }
            if let notice = offer.notice {
                NoticeText(text: notice, isWarning: offer.blocked).padding(12).background(.quinary, in: .rect(cornerRadius: 10))
            }
            if let steam = offer.steam { Text(steam.explanation).fixedSize(horizontal: false, vertical: true) }
            if let suggested = offer.suggested {
                Picker(Strings.Add.installAs, selection: $bottle) {
                    Text(Strings.Add.newProgram).tag(String?.none)
                    Text(Strings.Add.update(suggested.name)).tag(String?.some(suggested.id))
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if offer.asksAboutWindows { Toggle(Strings.Add.showInstaller, isOn: $showInstaller) }
            Text(Strings.Add.footnote(for: offer)).font(.footnote).foregroundStyle(.quiet)
        } buttons: {
            if let steam = offer.steam {
                Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
                accept
                AsyncButton(Strings.Add.button(for: steam.step)) { await model.take(steam.step) }.keyboardShortcut(.defaultAction)
            } else if offer.blocked {
                ClosingDefaultButton(title: Strings.Common.cancel) { model.sheet = nil }
                accept
            } else {
                Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
                accept.keyboardShortcut(.defaultAction)
            }
        }
    }

    private var accept: some View {
        AsyncButton(Strings.Add.button(for: offer)) {
            await model.accept(offer, bottle: bottle, showInstaller: showInstaller || !offer.silent)
        }
    }
}

extension Offer {
    /// The program this looks like an update for.
    var suggested: BottleChoice? { bottles.first { $0.id == suggestedBottle } }

    /// Steam is always installed without its windows; other installers show them unless they can do without.
    var asksAboutWindows: Bool { silent && action == .install }
}

/// Stands in for `AddSheet` while a large file is read.
struct CheckingSheet: View {
    @Environment(AppModel.self) private var model
    let file: String

    var body: some View {
        SheetLayout {
            SheetHeader(title: Strings.Add.checking, detail: Format.fileName(file), isBusy: true) { FileIcon(file: file) }
        } buttons: {
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
        }
    }
}

/// Stands in for `AddSheet` when the file cannot be used. Says which file, because several can be dropped at once.
struct UnreadableSheet: View {
    @Environment(AppModel.self) private var model
    let file: String
    let message: UiMessage

    private var canRetry: Bool { message.actions.contains(.retry) }

    var body: some View {
        SheetLayout {
            SheetHeader(title: message.title, detail: Format.fileName(file)) { FileIcon(file: file) }
            if !message.body.isEmpty { Text(Format.wrapping(message.body)).fixedSize(horizontal: false, vertical: true) }
        } buttons: {
            if message.logPath != nil, message.actions.contains(.showLog) {
                AsyncButton(Strings.title(of: .showLog)) { await model.run(.showLog, of: message, about: .app) }
            }
            if canRetry {
                Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
                Button(Strings.title(of: .retry)) { model.readAgain(file) }.keyboardShortcut(.defaultAction)
            } else if message.actions.contains(.chooseFile) {
                Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
                Button(Strings.title(of: .chooseFile)) { Task { await model.chooseInstead() } }.keyboardShortcut(.defaultAction)
            } else {
                ClosingDefaultButton(title: Strings.Common.ok) { model.sheet = nil }
            }
        }
    }
}
