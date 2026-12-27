import CoreBindings
import SwiftUI

/// The Settings window.
struct SettingsPane: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Form {
            Section(Strings.Shell.engine) {
                LabeledContent(engineVersion) { Text(size(model.storage?.engineBytes)) }
                HStack {
                    AsyncButton(Strings.Shell.saveCopy) { await model.saveEngineCopy() }
                    Button(Strings.Shell.engineLicenses) { if let storage = model.storage { model.reveal(storage.licencesDir) } }
                        .disabled(model.storage == nil)
                }
                .disabled(!model.library.isEngineReady)
            }
            Section(Strings.Shell.folders) {
                folder(Strings.Shell.launchersFolder, model.storage?.launchersDir)
                folder(Strings.Shell.filesFolder, model.storage?.filesDir)
                LabeledContent {
                    HStack {
                        AsyncButton(Strings.Shell.change) { await model.changeSteamFolder() }
                            .disabled(model.storage == nil)
                            .accessibilityLabel("\(Strings.Shell.change) \(Strings.Shell.steamFolder)")
                        HelpButton(topic: .steamGames)
                    }
                } label: {
                    Text(Strings.Shell.steamFolder)
                    PathText(path: model.storage?.steamDir ?? "")
                    Text(Strings.Shell.steamFolderDetail)
                }
            }
            Section(Strings.Shell.storage) {
                LabeledContent {
                    HStack {
                        Text(size(model.storage?.downloadsBytes))
                        AsyncButton(Strings.Shell.deleteDownloads) { await model.deleteDownloads() }
                            // While something is installed, its download is in use.
                            .disabled((model.storage?.downloadsBytes ?? 0) == 0 || !model.runningJobs.isEmpty)
                    }
                } label: {
                    Text(Strings.Shell.downloads)
                    Text(Strings.Shell.downloadsDetail)
                }
            }
            Section {
                LabeledContent {
                    AsyncButton(Strings.Shell.removeData) { await model.askToRemoveEverything() }
                        // The core refuses it while something is installed.
                        .disabled(model.phase != .ready || !model.runningJobs.isEmpty)
                } label: {
                    Text(Strings.Shell.uninstall)
                    Text(Strings.Shell.removeDataDetail)
                }
            }
        }
        .formStyle(.grouped)
        .frame(width: 540)
        .fixedSize(horizontal: false, vertical: true)
        // Read again whenever an installation starts or ends, and each time the window opens.
        .task(id: Reading(isReady: model.phase == .ready, isInstalling: !model.runningJobs.isEmpty)) {
            if model.phase == .ready { await model.loadStorage() }
        }
        .sheet(isPresented: Binding(get: { model.removal != nil }, set: { if !$0, !model.isLeaving { model.removal = nil } })) {
            if let removal = model.removal {
                RemovalSheet(removal: removal).interactiveDismissDisabled(removal.hasBegun)
                    // Without this macOS lets no app quit while a sheet is open, and the last page would lead nowhere.
                    .presentationPreventsAppTermination(removal.isOver ? false : nil)
            }
        }
        .failureAlert(isPresenting: model.removal == nil, settings: true)
        .onAppear { model.isSettingsOpen = true }
        .onDisappear { model.isSettingsOpen = false }
    }

    private struct Reading: Equatable {
        let isReady: Bool
        let isInstalling: Bool
    }

    private var engineVersion: String {
        if case .ready(let version) = model.library.engine { Strings.Shell.engineVersion(version) } else { Strings.Shell.noEngine }
    }

    private func size(_ bytes: UInt64?) -> String { bytes.map(Format.bytes) ?? "" }

    private func folder(_ title: String, _ folder: String?) -> some View {
        LabeledContent {
            Button(Strings.Common.showInFinder) { if let folder { model.reveal(folder) } }
                .disabled(folder == nil)
                .accessibilityLabel("\(Strings.Common.showInFinder), \(title)")
        } label: {
            Text(title)
            PathText(path: folder ?? "")
        }
    }
}
