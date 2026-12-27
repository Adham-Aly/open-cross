import CoreBindings
import SwiftUI

/// The engine worked before and is broken now. Without it there is nothing else to show.
struct BrokenEnginePage: View {
    let message: UiMessage

    var body: some View { TitlePage(title: message.title) { MessageAndButtons(message: message) } }
}

/// What went wrong and what can be done, below the title of a page.
private struct MessageAndButtons: View {
    @Environment(AppModel.self) private var model
    let message: UiMessage

    /// It cannot be waved away: there is no other page to show.
    private var buttons: [MessageButton] { model.buttons(for: message, about: .engine).filter { $0.action != .dismiss } }

    var body: some View {
        // A log explains, but it helps nobody any further.
        let suggestion = buttons.first { $0.action != .showLog }
        VStack(spacing: 20) {
            Text(message.body).foregroundStyle(.quiet).frame(maxWidth: 400)
            HStack(spacing: 12) {
                // The suggestion comes first in the message and, as the default button, last in the row.
                ForEach(buttons.filter { $0 != suggestion }.reversed()) { button($0) }
                if let suggestion {
                    button(suggestion).buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
                } else {
                    QuitButton()
                }
            }
            .controlSize(.large)
        }
    }

    private func button(_ button: MessageButton) -> some View {
        AsyncButton(button.title, role: button.role) { await model.run(button.action, of: message, about: .engine) }
    }
}

/// The core did not start, so there is nothing else to show.
struct CannotStartPage: View {
    @Environment(AppModel.self) private var model
    let message: UiMessage

    var body: some View {
        TitlePage(title: message.title) {
            VStack(spacing: 24) {
                Text(message.body).foregroundStyle(.quiet).textSelection(.enabled)
                HStack(spacing: 12) {
                    if message.actions.contains(.updateMac) {
                        Button(Strings.Shell.quit) { model.quit() }
                        suggestion(Strings.title(of: .updateMac)) { await model.run(.updateMac, of: message, about: .app) }
                    } else if message.isAboutTheMac {
                        QuitButton()
                    } else {
                        Button(Strings.Shell.quit) { model.quit() }
                        suggestion(Strings.title(of: .retry)) { await model.start() }
                    }
                }
                .controlSize(.large)
                if !message.isAboutTheMac {
                    HStack(spacing: 16) {
                        Button(Strings.title(of: .copyReport)) { model.showReport(ofFailedStart: message) }
                        if message.logPath != nil {
                            AsyncButton(Strings.title(of: .showLog)) { await model.run(.showLog, of: message, about: .app) }
                        }
                    }
                    .buttonStyle(.link)
                }
            }
        }
        .modifier(NoteAtFoot())
    }

    private func suggestion(_ title: String, action: @escaping @MainActor () async -> Void) -> some View {
        AsyncButton(title, action: action).buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
    }
}

/// macOS runs a downloaded app from a random read-only place until the user moves it.
struct MoveToApplicationsPage: View {
    var body: some View {
        TitlePage(title: Strings.Shell.moveTitle) {
            VStack(spacing: 24) {
                Text(Strings.Shell.moveDetail).foregroundStyle(.quiet)
                QuitButton().controlSize(.large)
            }
        }
    }
}

/// Behind the Settings window while our data is removed there, and after that.
struct LeavingPage: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if case .done = model.removal {
            TitlePage(title: Strings.Removal.doneTitle) {
                VStack(spacing: 24) {
                    Text(Strings.Removal.doneDetail).foregroundStyle(.quiet)
                    QuitButton().controlSize(.large)
                }
            }
        } else {
            StartingPage()
        }
    }
}

/// Reading the library takes a moment. Only a long one, after a crash for example, needs a sign of life.
struct StartingPage: View {
    @State private var isSlow = false

    var body: some View {
        ProgressView().controlSize(.large).accessibilityLabel(Strings.Shell.starting)
            .opacity(isSlow ? 1 : 0)
            .task {
                try? await Task.sleep(for: .milliseconds(500))
                isSlow = true
            }
    }
}

/// The app's icon, a title and something below it, centred in the window.
private struct TitlePage<Content: View>: View {
    let title: String
    @ViewBuilder let content: Content

    var body: some View {
        StillPage {
            VStack(spacing: 0) {
                Image(nsImage: NSApplication.shared.applicationIconImage).resizable()
                    .frame(width: 96, height: 96).accessibilityHidden(true)
                Text(title).font(.largeTitle).fontWeight(.semibold).accessibilityAddTraits(.isHeader)
                    .padding(.top, 16).padding(.bottom, 8)
                // Tall enough for the tallest of the pages that follow each other, so that icon and title stay in place.
                content.frame(minHeight: 132, alignment: .top)
            }
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: 480)
            .padding(.horizontal, 32)
        }
        .background { Glow().ignoresSafeArea() }
    }
}

/// A little of the icon's light on the window behind it.
private struct Glow: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        if contrast != .increased {
            GeometryReader { window in
                RadialGradient(
                    colors: [Color(red: 0.12, green: 0.72, blue: 0.70).opacity(colorScheme == .dark ? 0.16 : 0.14), .clear],
                    center: UnitPoint(x: 0.5, y: 0.3), startRadius: 0, endRadius: max(window.size.width, window.size.height) * 0.6)
            }
        }
    }
}

private struct QuitButton: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Button(Strings.Shell.quit) { model.quit() }.buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
    }
}
