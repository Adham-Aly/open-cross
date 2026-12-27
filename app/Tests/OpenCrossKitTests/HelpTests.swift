import AppKit
import CoreBindings
import SwiftUI
import Testing

@testable import OpenCrossKit

/// The round buttons with a question mark.
@MainActor @Suite struct Help {
    @Test(arguments: HelpTopic.allCases) func isShortAndInEverydayWords(topic: HelpTopic) {
        let text = Strings.Help.text(of: topic)
        for word in ["bottle", "dxmt", "prefix", "wine", "upload", "registry"] { #expect(!text.lowercased().contains(word), "\(word)") }
        let sentences = text.replacing(".exe", with: "").components(separatedBy: ". ").count
        #expect(sentences <= 4, "\(sentences): \(text)")
        #expect(text.count < 330)
        #expect(Strings.Help.controls(in: topic).allSatisfy(text.contains))
    }

    /// Where each is shown, with the controls that its text names.
    @Test(arguments: HelpTopic.allCases) func namesOnlyWhatIsThere(topic: HelpTopic) async throws {
        var open = Demo.notepad
        open.state = .running
        var rally = Demo.rally
        rally.fixes = [Demo.fixes[0].title]
        rally.problem = Demo.missingFiles(["fmod.dll"])
        let fixture = await Fixture(Demo.library([rally, Demo.steam, open]))
        var lone = Demo.offer("lone", .open)
        lone.missing = ["UnityPlayer.dll"]
        let words: String
        if topic == .steamGames {
            await fixture.model.loadStorage()
            AccessibilityTree.prepare()
            let host = NSHostingView(rootView: SettingsPane().environment(fixture.model))
            let window = OffscreenWindow(host, size: host.fittingSize)
            func shown() -> String {
                window.layoutIfNeeded()
                return AccessibilityTree(window).elements.map(\.words).joined(separator: "\n")
            }
            await eventually { shown().contains(Strings.Help.title(of: topic)) }
            words = shown()
        } else {
            let interface = Interface(fixture.model)
            switch topic {
            case .wholeFolder: fixture.model.sheet = .add(lone)
            case .window: fixture.model.showDetails(of: Demo.notepad.id)
            case .missingFile: fixture.model.showDetails(of: rally.id)
            case .graphics: fixture.model.sheet = .advanced(rally)
            case .graphicsOfOlderEngine:
                var older = rally
                older.hasAlternativeGraphics = false
                fixture.model.sheet = .advanced(older)
            case .fix: fixture.model.sheet = .fix(rally, Demo.fixes[1])
            case .undo: fixture.model.sheet = .undo(rally)
            case .delete: fixture.model.sheet = .delete(rally)
            case .setupFiles: fixture.model.sheet = .setupFiles(rally, Demo.setupFiles)
            case .steamGames: break
            }
            _ = try await interface.control(Strings.Help.title(of: topic))
            words = interface.words
        }
        #expect(words.contains(Strings.Help.title(of: topic)))
        for control in Strings.Help.controls(in: topic) {
            // A pop-up button says only what is chosen.
            let isChoice = [.graphics, .graphicsOfOlderEngine].contains(topic) && Strings.Program.graphicsChoices.contains { $0.1.hasPrefix(control) }
            #expect(isChoice || words.contains(control), "\(control)")
        }
    }

    @Test func theCardForAddingExplainsWhatToAdd() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        try await interface.press(Strings.Panel.help)
        try await interface.waitFor("the pictures") { interface.words.contains(Strings.Panel.folder) }
        #expect(interface.words.contains("You can delete the original."))
        try await interface.press(Strings.Common.done)
        await eventually { fixture.model.sheet == nil }
    }

    /// What is chosen or dropped there is added, and the pictures make room for it.
    @Test func thePicturesTakeWhatTheyShow() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        for kind in AddKind.allCases {
            fixture.model.showWhatToAdd()
            try await interface.press(Strings.Panel.chooseLabel(kind))
            await eventually { if case .add? = fixture.model.sheet { true } else { false } }
            #expect(fixture.desktop.kind == kind)
            fixture.model.sheet = nil
        }

        fixture.model.showWhatToAdd()
        try await interface.waitFor("the pictures") { interface.isShowingSheet && interface.words.contains(Strings.Panel.folder) }
        try await interface.dropOnSheet("/d/Paint Setup.exe")
        await eventually { fixture.model.sheet?.file == "/d/Paint Setup.exe" }
    }

    @Test func theEmptyLibraryAndTheSetupShowThem() async throws {
        let first = Library(engine: Demo.noEngine, programs: [], jobs: [])
        for library in [first, Demo.library([])] {
            let interface = Interface(await Fixture(library).model)
            for kind in AddKind.allCases { _ = try await interface.control(Strings.Panel.chooseLabel(kind)) }
            for words in [Strings.Panel.folder, Strings.Panel.archive, Strings.Panel.installer] { #expect(interface.words.contains(words)) }
            _ = try await interface.control(library == first ? Strings.Shell.getStarted : Strings.Common.addSteam)
        }
    }
}
