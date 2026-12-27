import CoreBindings
import Foundation
import Testing

@testable import OpenCrossKit

/// The real views on the real core, used through their accessibility actions.
@MainActor @Suite(.serialized, .timeLimit(.minutes(30))) struct TheInterface {
    @Test func fromTheFirstStartToAnEmptyLibraryAgain() async throws {
        try await Live.run(engine: false) { live in
            let model = live.model
            let interface = Interface(model)
            try await interface.press("Get Started")
            try await interface.control(Strings.Common.addSteam)

            try await interface.drop(try live.home.program("Paint Setup.exe", .installs(["Paint": .runsUntilStopped], after: 300)))
            try await interface.press("Install")
            try await interface.waitFor("the end of the sheet") { !interface.isShowingSheet }
            try await interface.control("Paint", state: "not opened yet")
            // The program is there a moment before its job has ended, which hands the selection over.
            try await live.until("the selection") { model.selectedProgram?.name == "Paint" }

            if !model.showsDetails { try await interface.perform("Show Details", on: "Paint") }
            try await interface.press("Open")
            try await interface.control("Paint", state: "opening")
            try await live.until("the session") { model.selectedProgram?.lastOpened != nil }
            try await interface.press("Stop")
            try await interface.control("Paint", state: "opened today")
            #expect(model.selectedProgram?.state == .idle)

            try await interface.press("Paint")
            try await interface.control("Paint", state: "opening")
            try await interface.perform("Stop", on: "Paint")
            try await interface.control("Paint", state: "opened today")

            try await interface.press("Delete…")
            try await interface.waitFor("the question") { interface.isShowingSheet }
            try await interface.press("Delete Paint")
            try await interface.control(Strings.Panel.chooseLabel(.folder))
            #expect(model.library.programs.isEmpty)
            #expect(model.failure == nil)
        }
    }

    @Test func anExpansionIsDroppedOnItsGame() async throws {
        try await Live.run { live in
            let interface = Interface(live.model)
            let game = try await live.install(try live.home.program("Game Setup.exe", .installs(["Game": .runsUntilStopped])))
            let file = try live.home.program("Far Lands Setup.exe", .installs(["Far Lands": .runsUntilStopped]))
            try await interface.drop(file, on: "Game")
            // Its own card shows the work, and nothing is asked.
            try await interface.control("Far Lands")
            #expect(!interface.isShowingSheet && live.model.failure == nil)
            #expect(Set(live.model.library.programs.map(\.bottle)) == [game.bottle])
            #expect(try live.program(game.id).canUndoInstall)
        }
    }

    @Test func whatIsDroppedBeforeTheSetupNeedsOneClick() async throws {
        try await Live.run(engine: false) { live in
            let interface = Interface(live.model)
            _ = try await interface.control("Get Started")
            try await interface.drop(try live.home.program("Paint Setup.exe", .installs(["Paint": .runsUntilStopped])))
            try await interface.waitFor("the promise") { interface.words.contains("“Paint Setup.exe” is added as soon as this is done.") }
            try await interface.press("Get Started")
            try await interface.control("Paint", state: "not opened yet")
            #expect(!interface.isShowingSheet && live.model.failure == nil)
        }
    }

    @Test func aFolderAsksOneQuestion() async throws {
        try await Live.run { live in
            let interface = Interface(live.model)
            for name in ["Alpha", "Beta"] { try live.home.program("\(name).exe", .runsUntilStopped, windows: false, in: "Tools") }
            try await interface.drop(live.home.folder.appending(path: "home/Tools").path)
            try await interface.waitFor("the question") { interface.words.contains("Which one starts “Tools”?") }
            let row = try #require(interface.elements().first { $0.words.hasPrefix("Beta.exe") })
            try await interface.press(row.words)
            try await live.until("it runs") { live.model.selectedProgram?.state == .running }
            #expect(Format.fileName(live.model.selectedProgram?.mainFile ?? "") == "Beta.exe")
            await live.model.stop(try #require(live.model.selectedProgram))
        }
    }

    @Test func aFailedInstallIsExplained() async throws {
        try await Live.run { live in
            let interface = Interface(live.model)
            try await interface.drop(try live.home.program("Odd Setup.exe", Behaviour(exit: 1603)))
            try await interface.press("Install")
            // The card, and beside it what happened.
            try await interface.control("Odd, not installed")
            _ = try await interface.waitFor("the explanation") { interface.words.contains("Its installer stopped with error 1603.") }
            try live.home.program("Odd Setup.exe", .installs(["Odd": .runsUntilStopped]))
            try await interface.press("Try Again")
            try await interface.control("Odd")
            #expect(live.model.shownJobs.isEmpty)
        }
    }

    @Test func alertsComeOneAfterAnother() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        for title in ["First", "Second"] {
            fixture.model.tell(Failure(message: Demo.message(title, title, "", []), subject: .app, again: nil))
        }
        for title in ["First", "Second"] {
            try await interface.waitFor("the alert “\(title)”") { interface.isShowingSheet && interface.words.contains(title) }
            try await interface.press("OK")
        }
        try await interface.waitFor("the end") { !interface.isShowingSheet && fixture.model.failure == nil }
    }
}
