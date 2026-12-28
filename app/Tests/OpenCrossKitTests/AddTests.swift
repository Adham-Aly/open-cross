import CoreBindings
import Foundation
import Testing

@testable import OpenCrossKit

@Suite struct AddOffers {
    @Test func theTitleAndTheButtonSayWhatHappens() {
        let install = Demo.offer("7-Zip", .install)
        #expect(Strings.Add.title(for: install) == "Install “7-Zip”?")
        #expect(Strings.Add.detail(for: install) == "Installer · 1.6\u{A0}MB")
        #expect(Strings.Add.button(for: install) == "Install")
        var open = Demo.offer("Game", .open)
        open.copiesFolder = "“Game” (1.2 GB)"
        #expect(Strings.Add.title(for: open) == "Open “Game”?")
        #expect(Strings.Add.detail(for: open) == "The folder “Game” (1.2 GB) will be copied.")
        #expect(Strings.Add.button(for: open) == "Open")
        open.blocked = true
        #expect(Strings.Add.button(for: open) == "Try Anyway")
        open.blocked = false
        open.steam = Demo.needsSteam(.add)
        #expect(Strings.Add.button(for: open) == "Try Anyway")
        #expect(Strings.Add.detail(for: open) == open.detail, "nothing is copied when Steam brings the game")
        #expect(
            [SteamStep.add, .install(app: nil), .open(program: "p")].map(Strings.Add.button(for:)) == ["Add Steam", "Open Steam", "Open"])
        let steam = Demo.offer("Steam", .addSteam)
        #expect(Strings.Add.title(for: steam) == "Add Steam?")
        #expect(Strings.Add.button(for: steam) == "Install")
    }

    @Test func onlyAMatchingProgramIsAskedAbout() {
        var offer = Demo.offer("Notepad++", .install)
        offer.bottles = [BottleChoice(id: "a", name: "7-Zip"), BottleChoice(id: "b", name: "Notepad++")]
        #expect(offer.suggested == nil)
        offer.suggestedBottle = "b"
        #expect(offer.suggested?.name == "Notepad++")
        offer.suggestedBottle = "gone"
        #expect(offer.suggested == nil)
    }

    @Test func onlyInstallersThatCanDoWithoutWindowsAreAskedAbout() {
        var offer = Demo.offer("7-Zip", .install)
        offer.silent = true
        #expect(offer.asksAboutWindows)
        offer.silent = false
        #expect(!offer.asksAboutWindows)
        offer.silent = true
        offer.action = .open
        #expect(!offer.asksAboutWindows)
        offer.action = .addSteam
        #expect(!offer.asksAboutWindows)
    }

    @Test func theListOfChoicesFitsItsRows() {
        #expect(ComponentsSheet.listHeight(of: 1) == ComponentsSheet.listHeight(of: 2))
        #expect(ComponentsSheet.listHeight(of: 5) > ComponentsSheet.listHeight(of: 2))
        #expect(ComponentsSheet.listHeight(of: 7) == ComponentsSheet.listHeight(of: 700))
    }
}

@MainActor @Suite struct AddJobs {
    private func status(_ phase: JobPhase, _ change: (inout JobView) -> Void = { _ in }) async -> JobStatus {
        var job = Demo.job("j", "Paint", phase)
        change(&job)
        return await Fixture(Demo.library(jobs: [job])).model.status(of: job)
    }

    @Test func everyPhaseHasItsStatus() async {
        #expect(await status(.waiting) == .queued)
        #expect(await status(.downloading) { $0.fraction = 0.2 } == .working(fraction: 0.2))
        #expect(await status(.preparing) == .working(fraction: nil))
        #expect(await status(.installing) == .working(fraction: nil))
        #expect(await status(.finishing) == .working(fraction: nil))
        #expect(await status(.failed) == .failed)
        #expect(await status(.installing) { $0.cancelling = true } == .cancelling)
        #expect(await status(.preparing) { $0.choices = Demo.choices } == .asking)
        #expect(await status(.failed) { $0.choices = Demo.choices } == .failed)
        #expect(await status(.installing) { $0.quietMinutes = 12 } == .quiet(minutes: 12))
        #expect(
            await status(.installing) {
                $0.quietMinutes = 12
                $0.installerVisible = true
            } == .working(fraction: nil))
    }

    @Test func theCardSaysWhatGoesOnAndWarnsOnlyWhenSomethingIsWrong() async {
        func words(_ phase: JobPhase, _ status: JobStatus) -> String { Strings.Add.words(for: status, of: Demo.job("j", "Paint", phase)) }
        #expect(words(.downloading, .working(fraction: 0.2)) == "Downloading… \(0.2.formatted(.percent.precision(.fractionLength(0))))")
        #expect(words(.installing, .working(fraction: nil)) == "Installing…")
        #expect(words(.waiting, .queued) == "Waiting…")
        #expect(words(.installing, .quiet(minutes: 10)) == "Taking a while…")
        #expect(words(.preparing, .asking) == "Needs your choice")
        #expect(words(.installing, .cancelling) == "Canceling…")
        #expect(words(.failed, .failed) == "Not installed")
        #expect(JobStatus.quiet(minutes: 10).needsAttention && JobStatus.failed.needsAttention)
        for status in [JobStatus.queued, .working(fraction: nil), .working(fraction: 0.5), .asking, .cancelling] {
            #expect(!status.needsAttention)
        }
    }

    @Test func theDetailNeverRepeatsTheStep() {
        func detail(_ phase: JobPhase, _ text: String) -> String? {
            Strings.Add.detail(of: Demo.job("j", "Paint", phase, detail: text), .working(fraction: nil))
        }
        #expect(detail(.downloading, "9 of 44 MB") == "9 of 44 MB")
        #expect(detail(.preparing, "Unpacking") == "Unpacking")
        #expect(detail(.preparing, "Preparing") == nil)
        #expect(detail(.installing, "") == nil)
        var visible = Demo.job("j", "Paint", .installing, detail: "Installing")
        visible.installerVisible = true
        #expect(Strings.Add.detail(of: visible, .working(fraction: nil)) == "Follow the steps in the installer’s window.")
    }

    @Test func aComponentShowsTheIconOfItsProgram() async {
        var job = Demo.job("j", "DirectX", .downloading, kind: .component)
        job.program = Demo.sevenZip.id
        let model = await Fixture(Demo.library(jobs: [job])).model
        #expect(model.icon(of: job) == .file(Demo.sevenZip.iconPath))
        job.iconPath = "/own.png"
        #expect(model.icon(of: job) == .file("/own.png"))
        job.iconPath = nil
        job.program = "gone"
        #expect(model.icon(of: job) == .file(nil))
    }

    /// Each button of each message an installation can end with makes the call it promises.
    @Test(arguments: Demo.jobFailures) func everyFailureLeadsSomewhere(message: UiMessage) async throws {
        let calls: [UiAction: String] = [
            .retry: "retry j same", .showInstaller: "retry j showInstaller", .stopAndContinue: "retry j stopFirst",
            .useLocalFile: "retry j localFile(path: \"/f.exe\")", .removeProgram: "dismissJob j", .dismiss: "dismissJob j",
            .showLog: "logPath j", .copyReport: "report j", .chooseFile: "dismissJob j",
        ]
        let failed = Demo.job("j", "Paint", .failed, message: message)
        let offered = await Fixture(Demo.library(jobs: [failed])).model.buttons(for: message, about: .job("j")).map(\.action)
        // A failed job has nothing to choose from.
        #expect(offered == message.actions.filter { $0 != .chooseProgram })
        for action in offered {
            let fixture = await Fixture(Demo.library(jobs: [failed]))
            fixture.desktop.file = "/f.exe"
            await fixture.model.run(action, of: message, about: .job("j"))
            await eventually { fixture.core.calls.last == calls[action] }
            #expect(fixture.model.failure == nil)
            // Another file may be a folder, an archive or an installer.
            if action == .chooseFile { #expect(fixture.model.sheet == .whatToAdd) }
        }
    }

    @Test func demoStatesHaveTheirOwnNames() {
        let names = DemoState.all.map(\.name)
        #expect(Set(names).count == names.count)
    }
}
