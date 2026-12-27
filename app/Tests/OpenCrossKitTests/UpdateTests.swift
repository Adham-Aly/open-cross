import CoreBindings
import Foundation
import Sparkle
import Testing

@testable import OpenCrossKit

@MainActor @Suite struct UpdateTests {
    @Test func aDevelopmentCopyLeavesThePreferencesOfTheRealAppAlone() {
        #expect(Updates.apply(to: Brand.bundleID, environment: [:]))
        #expect(!Updates.apply(to: Brand.bundleID, environment: ["OPENCROSS_HOME": "/elsewhere"]))
        #expect(Updates.apply(to: "\(Brand.bundleID).test", environment: ["OPENCROSS_HOME": "/elsewhere"]))
        #expect(!Updates.apply(to: nil, environment: [:]))
    }

    @Test func aLibraryAtRestCanBeUpdated() async {
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: [])).model
        #expect(!model.isInUse)
        await model.untilNothingIsInUse()
    }

    @Test func anOpenQuestionAndWhatFollowsItKeepTheAppOpen() async {
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: [])).model
        for sheet in [AppModel.Sheet.delete(Demo.notepad, .deleting), .earlierSaves(Demo.notepad, isWorking: true), .rename(Demo.notepad)] {
            model.sheet = sheet
            #expect(model.isInUse)
            model.sheet = nil
        }
        #expect(!model.isInUse)
        model.failure = Failure(message: Demo.downloadFailed, subject: .app, again: nil)
        #expect(model.isInUse)
        model.failure = nil
        for removal in [AppModel.Removal.measuring, .removing, .done(staying: [])] {
            model.removal = removal
            #expect(model.isInUse)
        }
        #expect(model.inUse.isEmpty && Strings.Update.waitsDetail(model.inUse).hasPrefix("Finish what is open"))
    }

    @Test func workWithoutASheetKeepsTheAppOpen() async {
        let fixture = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: []))
        let model = fixture.model
        fixture.core.hold("undoInstall")
        let work = Task { await model.undoInstall(of: Demo.notepad) }
        await eventually { fixture.core.calls.contains { $0.hasPrefix("undoInstall") } }
        #expect(model.isInUse && model.sheet == nil && model.inUse.isEmpty)
        fixture.core.release("undoInstall")
        await model.untilNothingIsInUse()
        await work.value
        #expect(!model.isInUse)
    }

    @Test func everyFaultHasOurWordsAndAWayOn() {
        func alert(_ code: SUError, isDownloading: Bool = false) -> UpdateAlert {
            UpdateAlert(NSError(domain: SUSparkleErrorDomain, code: Int(code.rawValue)), isDownloading: isDownloading)
        }
        #expect(alert(.signatureError).title == Strings.Update.refused && alert(.validationError) == alert(.signatureError))
        let inside = NSError(domain: SUSparkleErrorDomain, code: Int(SUError.validationError.rawValue))
        let around = NSError(domain: SUSparkleErrorDomain, code: Int(SUError.installationError.rawValue), userInfo: [NSUnderlyingErrorKey: inside])
        #expect(UpdateAlert(around) == alert(.validationError))
        #expect(alert(.appcastParseError).title == Strings.Update.notLooked)
        #expect(alert(.downloadError).title == Strings.Update.notLooked)
        #expect(alert(.downloadError, isDownloading: true).title == Strings.Update.notDownloaded)
        #expect(alert(.runningFromDiskImageError).title == Strings.Shell.moveTitle && !alert(.runningFromDiskImageError).canTryAgain)
        #expect(alert(.installationError).title == Strings.Update.notInstalled)
        #expect(UpdateAlert(URLError(.badURL)) == alert(.installationError))
    }

    @Test func whatIsBeingInstalledIsNamed() async {
        let jobs = [Demo.job("j", "Paint", .installing), Demo.job("f", "Broken", .failed)]
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: jobs)).model
        #expect(model.inUse == ["“Paint”"])
        #expect(Strings.Update.waitsDetail(model.inUse).hasPrefix("In use now: “Paint”. "))
    }

    @Test func theUpdateGoesOnWhenTheLastProgramHasClosed() async {
        let model = await Fixture(Library(engine: Demo.library().engine, programs: [Demo.notepad], jobs: [])).model
        await model.open(Demo.notepad)
        #expect(model.inUse == ["“\(Demo.notepad.name)”"])
        var goesOn = false
        let waiting = Task {
            await model.untilNothingIsInUse()
            goesOn = true
        }
        try? await Task.sleep(for: .milliseconds(50))
        #expect(!goesOn)
        await model.stop(Demo.notepad)
        await waiting.value
        #expect(goesOn && model.inUse.isEmpty)
    }
}
