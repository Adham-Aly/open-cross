import CoreBindings
import Foundation
import SwiftUI
import Testing

@testable import OpenCrossKit

/// Files, updates and installers for a program that is there already.
@MainActor @Suite struct GivingAProgramSomething {
    @Test func whatIsClearIsDoneWithoutAQuestion() async throws {
        let fixture = await Fixture()
        await fixture.model.give(["/d/fmod.dll", "/d/bink.dll"], to: try fixture.notepad)
        #expect(fixture.core.calls.last == "dropOn notepad /d/fmod.dll,/d/bink.dll")
        #expect(fixture.model.sheet == nil && fixture.model.selection == "notepad")
        await eventually { fixture.model.program("notepad")?.additions.isEmpty == false }
        #expect(fixture.model.failure == nil)
    }

    @Test func itsOwnCardShowsTheWork() async throws {
        let fixture = await Fixture()
        let cards = fixture.model.cards.count
        var job = Demo.job("w", "fmod.dll", .installing, kind: .addition, fraction: 0.3)
        (job.program, job.work) = ("notepad", .adding)
        await fixture.core.demo.publish(job)
        await eventually { fixture.model.job("w") != nil }
        #expect(fixture.model.cards.count == cards, "no second card")
        #expect(fixture.model.work(on: Demo.notepad) == nil, "a ring for a moment would only flicker")
        await eventually { fixture.model.work(on: Demo.notepad)?.id == "w" }
        #expect(fixture.model.target(of: job) == "notepad")
        #expect(fixture.model.wordsForWork(on: Demo.notepad)?.hasPrefix("Adding files… 30") == true, "for VoiceOver")
        #expect(StatusLine.isNeeded(for: Demo.notepad, in: fixture.model))

        job.phase = .done
        await fixture.core.demo.publish(job)
        await eventually { fixture.model.justDone["notepad"] == .adding }
        #expect(fixture.model.work(on: Demo.notepad) == nil)
        #expect(fixture.desktop.actions.contains(.announce("Notepad++: files added")))
    }

    /// The program has no fault, so its card says nothing and Play stays.
    @Test func whatCouldNotBeAddedIsAnAlertOfItsOwn() async throws {
        let fixture = await Fixture()
        let notepad = try fixture.notepad
        var job = Demo.job("w", "Frost.zip", .failed, kind: .addition, message: Demo.damaged("Frost.zip"))
        (job.program, job.work) = ("notepad", .adding)
        await fixture.core.demo.publish(job)
        await eventually { fixture.model.failure?.message.title == "“Frost.zip” is damaged" }
        #expect(fixture.model.work(on: notepad) == nil && fixture.model.wordsForWork(on: notepad) == nil && !fixture.model.showsDetails)
        let failure = try #require(fixture.model.failure)
        #expect(fixture.model.buttons(for: failure).map(\.action) == [.copyReport, .dismiss])
        await fixture.model.answer(failure, with: .dismiss)
        await eventually { fixture.model.library.jobs.isEmpty }
    }

    @Test func whatCouldNotBeAddedCanBeTriedAgain() async throws {
        let fixture = await Fixture()
        var job = Demo.job("w", "fmod.dll", .failed, kind: .addition, message: Demo.diskFull)
        (job.program, job.work) = ("notepad", .adding)
        await fixture.core.demo.publish(job)
        await eventually { fixture.model.failure != nil }
        let failure = try #require(fixture.model.failure)
        #expect(fixture.model.buttons(for: failure).map(\.action).contains(.retry))
        await fixture.model.answer(failure, with: .retry)
        #expect(fixture.core.calls.contains("retry w same"))
    }

    /// Nobody is asked to stop a game before the archive for it was found to be good.
    @Test func whatIsForAProgramThatRunsStopsItFirst() async throws {
        let fixture = await Fixture()
        var job = Demo.job(
            "w", "Mod.zip", .failed, kind: .addition, message: Demo.message("bottle-busy", "Textsmith is open", "", [.stopAndContinue, .dismiss]))
        (job.program, job.work) = ("notepad", .adding)
        await fixture.core.demo.publish(job)
        await eventually { fixture.model.failure != nil }
        let failure = try #require(fixture.model.failure)
        #expect(fixture.model.buttons(for: failure).map(\.action) == [.stopAndContinue, .dismiss])
        await fixture.model.answer(failure, with: .stopAndContinue)
        #expect(fixture.core.calls.contains("retry w stopFirst"))
    }

    /// A hidden program has no card, so its job needs one.
    @Test func workOnAHiddenProgramHasACard() async {
        var hidden = Demo.notepad
        hidden.shown = false
        var job = Demo.job("w", "fmod.dll", .installing, kind: .addition)
        job.program = hidden.id
        let model = await Fixture(Demo.library([hidden, Demo.sevenZip], jobs: [job])).model
        #expect(model.cards.contains { $0.id == "w" })
    }

    @Test func aDocumentIsOpenedOrAskedAbout() async throws {
        let fixture = await Fixture()
        await fixture.model.give(["/d/letter.txt"], to: try fixture.notepad)
        #expect(fixture.model.sheet == .access(try fixture.notepad, file: "/d/letter.txt"))
        #expect(fixture.model.failure == nil)
    }

    @Test func anotherProgramIsOfferedAsOne() async throws {
        let fixture = await Fixture()
        await fixture.model.give(["/d/another.exe"], to: try fixture.notepad)
        await eventually { if case .add? = fixture.model.sheet { true } else { false } }
        #expect(!fixture.core.calls.contains { $0.hasPrefix("addTo") })
    }

    @Test(arguments: [true, false]) func whatIsUnclearIsAskedOnce(belongs: Bool) async throws {
        let fixture = await Fixture()
        await fixture.model.give(["/d/unclear.exe"], to: try fixture.notepad)
        guard case .belongs(let dropped)? = fixture.model.sheet else { return #expect(Bool(false), "no question") }
        #expect(dropped.name == "unclear.exe" && !dropped.isNew)
        await fixture.model.answer(dropped, belongs: belongs)
        await eventually { fixture.core.calls.last == (belongs ? "addTo notepad /d/unclear.exe" : "inspect /d/unclear.exe") }
    }

    /// It cannot start without a file, and these were brought because of that.
    @Test func forAMissingFileNothingIsAsked() async throws {
        var rally = Demo.rally
        rally.problem = Demo.missingFiles(["fmod.dll"])
        let fixture = await Fixture(Demo.library([rally]))
        fixture.desktop.files = ["/d/unclear.dll"]
        await fixture.model.run(.addFile, of: try #require(rally.problem), about: .program(rally.id))
        #expect(fixture.model.sheet == nil)
        #expect(fixture.core.calls.suffix(2) == ["dropOn \(rally.id) /d/unclear.dll", "addTo \(rally.id) /d/unclear.dll"])
        await eventually { fixture.model.program(rally.id)?.state == .running }
        #expect(fixture.model.program(rally.id)?.problem == nil)
    }

    /// Nothing went wrong, so there is no alert, no mark on the card and no word that files were added.
    @Test(arguments: [("same.zip", true), ("notes.zip", false)]) func whatChangesNothingIsOneCalmLine(file: String, canBeProgram: Bool) async throws {
        let fixture = await Fixture()
        let notepad = try fixture.notepad
        let interface = Interface(fixture.model)
        await fixture.model.give(["/d/\(file)"], to: notepad)
        let words = canBeProgram
            ? "Notepad++ already has these files. Nothing was changed." : "There is nothing in “notes.zip” that belongs to Notepad++."
        try await interface.waitFor("the line") { interface.words.contains(words) }
        #expect(fixture.model.failure == nil && fixture.model.justDone.isEmpty && fixture.model.work(on: notepad) == nil)
        #expect(!fixture.desktop.actions.contains { if case .announce(let said) = $0 { said.contains("files added") } else { false } })
        await eventually { fixture.model.note?.files.isEmpty == !canBeProgram }

        try await interface.press(Strings.title(of: .copyReport))
        try await interface.press(Strings.Common.cancel)
        if canBeProgram {
            try await interface.press(Strings.Add.asNewProgram)
            await eventually { if case .add(let offer)? = fixture.model.sheet { offer.path == "/d/same.zip" } else { false } }
        } else {
            try await interface.press(Strings.LibraryPage.closeMessage)
        }
        await eventually { fixture.model.note == nil && fixture.model.library.jobs.isEmpty && fixture.model.given.isEmpty }
    }

    @Test func whatDoesNotFitSaysWhy() async throws {
        let fixture = await Fixture()
        await fixture.model.give(["/d/unfit.dll"], to: try fixture.notepad)
        #expect(fixture.model.failure?.message.code == "wrong-kind-of-file")
    }

    @Test func anOpenProgramIsStoppedWhenAsked() async throws {
        var open = Demo.notepad
        open.state = .running
        let fixture = await Fixture(Demo.library([open]))
        await fixture.model.give(["/d/fmod.dll"], to: open)
        let failure = try #require(fixture.model.failure)
        #expect(fixture.model.buttons(for: failure).map(\.action) == [.stopAndContinue, .dismiss])
        await fixture.model.answer(failure, with: .stopAndContinue)
        await eventually { fixture.model.program("notepad")?.additions.count == 1 }
    }

    @Test func addedFilesCanBeTakenBack() async throws {
        let library = Demo.library(DemoState.added)
        let fixture = await Fixture(library)
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: Demo.rally.id)
        try await interface.press("\(Strings.LibraryPage.removeAdded) \(Strings.LibraryPage.addedFiles)")
        try await interface.press("fmod.dll, Yesterday")
        try await interface.press(Strings.Common.remove)
        await eventually { fixture.model.program(Demo.rally.id)?.additions.map(\.id) == ["1"] }
        #expect(fixture.core.calls.contains("removeAdditions \(Demo.rally.id) 2"))
    }

    @Test func newsEndWhenTheDetailsWereSeen() async throws {
        var rally = Demo.rally
        rally.news = "OpenCross changed the graphics setting so this game can start."
        let fixture = await Fixture(Demo.library([rally, Demo.notepad]))
        fixture.model.selection = Demo.notepad.id
        fixture.model.showsDetails = true
        fixture.model.selection = rally.id
        for _ in 0..<20 { await Task.yield() }
        #expect(!fixture.core.calls.contains("seenNews \(rally.id)"), "it is being read")
        fixture.model.showsDetails = false
        await eventually { fixture.model.program(rally.id)?.news == nil }
        #expect(fixture.core.calls.filter { $0 == "seenNews \(rally.id)" }.count == 1)
    }

    @Test func anArchiveCanAskWhereItBelongs() async throws {
        let fixture = await Fixture()
        await fixture.model.give(["/d/mod.zip"], to: try fixture.notepad)
        await eventually { if case .belongs? = fixture.model.sheet { true } else { false } }
        guard case .belongs(let dropped)? = fixture.model.sheet, case .job(let job) = dropped.source else { return #expect(Bool(false)) }
        #expect(dropped.name == "mod.zip", "not the program, which its job is named after")
        await fixture.model.answer(dropped, belongs: false)
        #expect(fixture.core.calls.last == "answerDrop \(job) false")
        await eventually { fixture.model.library.programs.contains { $0.name == "mod" } }
    }

    @Test func leavingThatQuestionEndsTheJob() async throws {
        let fixture = await Fixture()
        await fixture.model.give(["/d/mod.zip"], to: try fixture.notepad)
        await eventually { if case .belongs? = fixture.model.sheet { true } else { false } }
        guard case .belongs(let dropped)? = fixture.model.sheet else { return }
        await fixture.model.leaveOpen(dropped)
        await eventually { fixture.model.runningJobs.isEmpty }
        #expect(fixture.model.program("notepad")?.additions.isEmpty == true)
    }
}

@MainActor @Suite struct QuestionsWhileAdding {
    @Test func aPasswordIsAskedUntilItIsRight() async throws {
        let fixture = await Fixture()
        fixture.model.add(["/d/locked.exe"])
        await eventually { if case .add? = fixture.model.sheet { true } else { false } }
        guard case .add(let offer)? = fixture.model.sheet else { return }
        await fixture.model.accept(offer, bottle: nil, showInstaller: false)
        func asking(wrong: Bool) -> JobView? {
            guard case .password(let job)? = fixture.model.sheet, case .password(_, wrong)? = job.question else { return nil }
            return job
        }
        await eventually { asking(wrong: false) != nil }
        await fixture.model.answer(password: "guess", for: try #require(asking(wrong: false)))
        await eventually { asking(wrong: true) != nil }
        await fixture.model.answer(password: "open sesame", for: try #require(asking(wrong: true)))
        await eventually { fixture.model.selectedProgram?.name == "locked" }
        #expect(!String(reflecting: fixture.model.library).contains("sesame"))
    }

    /// Typed into the field that a person sees.
    @Test func thePasswordFieldHidesWhatIsTyped() async throws {
        var job = Demo.job("j", "Ember Rally", .preparing)
        job.question = .password(archive: "Ember Rally.rar", wrong: false)
        let fixture = await Fixture(Demo.library(jobs: [job]))
        let interface = Interface(fixture.model)
        fixture.model.sheet = .password(job)
        let field = try await interface.control(Strings.Add.password)
        #expect(AccessibilityTree.text("accessibilitySubrole", of: field.object) == NSAccessibility.Subrole.secureTextField.rawValue)
        #expect(interface.words.contains("“\(Strings.Add.continueButton)” (off)"))
    }

    @Test func componentsAreForAProgram() async throws {
        let fixture = await Fixture()
        fixture.model.add(["/d/vc_redist.exe"])
        await eventually { if case .components? = fixture.model.sheet { true } else { false } }
        guard case .components(let offer)? = fixture.model.sheet else { return }
        let programs = fixture.model.programs(for: offer)
        #expect(programs.first?.id == "notepad", "the last used first")
        #expect(!programs.contains { $0.isSteam })
        let interface = Interface(fixture.model)
        try await interface.waitFor("the question") { interface.words.contains(Strings.Add.componentsTitle) }
        #expect(interface.words.contains("“\(Strings.Add.add)” (off)"), "no program needs them, so none is chosen for the person")
        await fixture.model.accept(components: offer, for: try fixture.notepad)
        #expect(fixture.core.calls.last == "install /d/vc_redist.exe bottle-notepad false")
    }

    @Test func theProgramThatNeedsThemIsChosen() async throws {
        let fixture = await Fixture()
        var offer = Demo.offer("vc_redist", .install)
        offer.componentsOnly = true
        offer.bottles = [Demo.notepad, Demo.sevenZip].map { BottleChoice(id: $0.bottle, name: $0.name) }
        offer.neededBy = [Demo.sevenZip.id]
        let interface = Interface(fixture.model)
        fixture.model.sheet = .components(offer)
        // The toolbar has an Add too.
        try await interface.waitFor("the question") { interface.isShowingSheet && interface.words.contains(Strings.Add.componentsTitle) }
        try await interface.press(Strings.Add.add)
        await eventually { fixture.core.calls.last == "install \(offer.path) \(Demo.sevenZip.bottle) false" }
    }

    @Test func aLoneProgramAsksForItsFolder() async throws {
        let fixture = await Fixture()
        fixture.desktop.files = ["/d/Tidefall.zip"]
        fixture.model.add(["/d/lone.exe"])
        let interface = Interface(fixture.model)
        try await interface.press(Strings.title(of: .chooseFile))
        await eventually { fixture.model.sheet?.file == "/d/Tidefall.zip" }
        #expect(fixture.model.failure == nil)
    }

    /// One after the other, and the rest goes by itself.
    @Test func theMissingFilesCompleteIt() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        fixture.model.add(["/d/lone.exe"])
        fixture.desktop.files = ["/e/UnityPlayer.dll"]
        try await interface.press(Strings.title(of: .chooseFile))
        try await interface.waitFor("what is still missing") { interface.words.contains("baselib.dll") && !interface.words.contains("UnityPlayer.dll") }

        fixture.desktop.files = ["/e/other.dll"]
        try await interface.press(Strings.title(of: .chooseFile))
        await eventually { fixture.model.failure?.message.code == "not-in-it" }
        #expect(fixture.core.calls.last { $0.hasPrefix("inspect") } == "inspect /d/lone.exe /e/other.dll", "alone it is refused with the reason")
        #expect(fixture.model.sheet?.file == "/d/lone.exe", "the question is still open")
        fixture.model.failure = nil

        fixture.desktop.files = ["/f/baselib.dll"]
        try await interface.press(Strings.title(of: .chooseFile))
        await eventually { fixture.core.calls.contains("install /d/lone.exe nil false /e/UnityPlayer.dll,/f/baselib.dll") }
        await eventually { fixture.model.selectedProgram?.state == .running }
        #expect(fixture.model.sheet == nil)
    }

    @Test func aLoneProgramSaysWhatItLacks() {
        func words(_ count: Int) -> String { Strings.Add.filesMissingDetail("Rocket.exe", (1...count).map { "\($0).dll" }, isWholeFolder: false) }
        #expect(words(2) == "“Rocket.exe” needs what was beside it: 1.dll and 2.dll. Add the whole folder it came from instead.")
        #expect(words(4).contains("3.dll and 4.dll."))
        #expect(words(8).contains("2.dll, 3.dll and 5 more."))
    }

    /// Its folder would come along, but that is not what the person has given.
    @Test func anExeInTheWrongPlaceAsksForItsFolder() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        var offer = Demo.offer("Rocket", .open)
        (offer.missing, offer.copiesFolder) = (["rocket.dll"], "“Desk” (2\u{A0}MB)")
        fixture.model.sheet = .add(offer)
        try await interface.waitFor("what is missing") { interface.words.contains(Strings.Add.filesMissing) }
        #expect(interface.words.contains("Add the whole folder it came from instead."))
    }

    /// The whole folder was given, so it is not asked for.
    @Test func anIncompleteFolderSaysWhatItLacks() async throws {
        let fixture = await Fixture()
        fixture.model.add(["/d/incomplete"])
        let interface = Interface(fixture.model)
        try await interface.waitFor("what is missing") { interface.words.contains("“incomplete” is not complete") }
        #expect(interface.words.contains("It needs rally_core.dll, which is not in its folder."))
        try await interface.control(Strings.title(of: .addFile))
        try await interface.press(Strings.Add.addAnyway)
        await eventually { fixture.core.calls.contains("install /d/incomplete nil false") }
    }

    @Test func aLoneProgramCanBeAddedAnyway() async throws {
        let fixture = await Fixture()
        fixture.model.add(["/d/lone.exe"])
        let interface = Interface(fixture.model)
        try await interface.press(Strings.Add.addAnyway)
        await eventually { fixture.core.calls.contains("install /d/lone.exe nil false") }
    }

    @Test func theOriginalCanGoIsSaidOnceInALife() async throws {
        let fixture = await Fixture()
        await fixture.model.accept(Demo.offer("Paint Setup", .install), bottle: nil, showInstaller: false)
        await eventually { fixture.model.selectedProgram?.name == "Paint Setup" }
        #expect(fixture.model.note == nil, "nothing was copied")
        for name in ["Ember", "Orbit"] {
            await fixture.model.accept(Demo.offer(name, .open), bottle: nil, showInstaller: false)
            await eventually { fixture.model.selectedProgram?.name == name && fixture.model.selectedProgram?.state == .running }
            #expect(fixture.model.note == nil, "nobody knows yet whether the copy works")
            await fixture.model.stop(try #require(fixture.model.selectedProgram))
            #expect(fixture.model.note?.text == (name == "Ember" ? "Ember was copied into OpenCross. You can delete the original." : nil))
        }
        #expect(fixture.model.note == nil, "the next action ends it")
    }

    @Test func aLineGoesByItselfWhileSomebodyCanReadIt() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        fixture.model.noteStays = .milliseconds(50)
        fixture.model.note = .init(text: "It is done.")
        try await interface.waitFor("the line") { interface.words.contains("It is done.") }
        try await Task.sleep(for: .milliseconds(300))
        #expect(fixture.model.note != nil, "the window is behind others")
        fixture.model.isInFront = true
        try await interface.waitFor("its end") { !interface.words.contains("It is done.") }
    }
}

@MainActor @Suite struct WhichProgramStartsIt {
    @Test func aFolderIsAskedAboutWithoutAnotherQuestion() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        fixture.model.add(["/d/choose me"])
        try await interface.control("Tidefall.exe", state: Strings.Add.suggested)
        #expect(!interface.words.contains(Strings.Add.continueButton))
        try await interface.press("Editor.exe, Level Editor · Editor")
        await eventually { fixture.model.selectedProgram?.state == .running }
        #expect(fixture.core.calls.filter { $0.hasPrefix("inspect") || $0.hasPrefix("install") || $0.hasPrefix("choose") || $0.hasPrefix("open") }.map {
            $0.split(separator: " ")[0]
        } == ["inspect", "install", "choosePrograms", "openProgram"])
        #expect(fixture.core.calls.contains { $0.hasSuffix("Game/Editor/Editor.exe") })
    }

    @Test func theSuggestionComesFirstAndNothingHides() {
        var files = Demo.startFiles
        files.swapAt(0, 3)
        let choices = ProgramChoices(files, inUse: files[4].id)
        #expect(choices.likely.map(\.name) == ["Ember.exe", "EmberLauncher.exe", "TrackEditor.exe", "unins000.exe"], "what is in use is never hidden")
        #expect(choices.others.map(\.name) == ["UnityCrashHandler64.exe"])
        #expect(!choices.isLong && ProgramChoices(Demo.manyFiles).isLong)
        #expect(Set(ProgramChoices(Demo.manyFiles).shown(search: "", all: true, withOthers: true).map(\.id)).count == Demo.manyFiles.count)
    }

    /// So that "Other files" is in sight from the start.
    @Test func manyLikelyOnesAreShownOnlyWhenAsked() {
        let choices = ProgramChoices(Demo.manyFiles)
        #expect(choices.likely.count == 10 && choices.hidesSome)
        #expect(choices.shown(search: "", all: false, withOthers: false).count == 4)
        #expect(choices.shown(search: "", all: true, withOthers: false).count == 10)
        let last = choices.likely[9]
        #expect(ProgramChoices(Demo.manyFiles, inUse: last.id).shown(search: "", all: false, withOthers: false).last == last)
    }

    @Test func aDescriptionIsNoEcho() {
        func detail(_ name: String, _ description: String, _ folder: String) -> String {
            var file = FoundProgram(path: name, name: name, folder: folder, iconPath: nil)
            file.description = description
            return Strings.Add.detail(of: file)
        }
        #expect(detail("Tidefall.exe", "Tidefall", "") == "")
        #expect(detail("LowOrbit.exe", "Low Orbit", "Bin") == "Bin")
        #expect(detail("Editor.exe", "Level Editor", "Tools") == "Level Editor · Tools")
    }

    @Test func searchingFindsNamesDescriptionsAndPlaces() {
        let choices = ProgramChoices(Demo.manyFiles)
        func found(_ search: String) -> [String] { choices.shown(search: search, all: false, withOthers: false).map(\.name) }
        #expect(found("CRASH") == ["UnityCrashHandler64.exe"], "among the other files too")
        #expect(found("sound") == ["SoundTest.exe"])
        #expect(found("win64 helper 12") == ["helper_12.exe"])
        #expect(found("abc").isEmpty)
        #expect(found("  ") == choices.likely.prefix(4).map(\.name))
    }

    @Test func theArrowsStopAtTheEnds() {
        let choices = ProgramChoices(Demo.startFiles)
        let ids = choices.likely.map(\.id)
        #expect(choices.next(after: nil, in: choices.likely, by: 1) == ids[0])
        #expect(choices.next(after: nil, in: choices.likely, by: -1) == ids[2])
        #expect(choices.next(after: ids[2], in: choices.likely, by: 1) == ids[2])
        #expect(choices.next(after: ids[1], in: choices.likely, by: -1) == ids[0])
        #expect(choices.next(after: "gone", in: [], by: 1) == nil)
    }
}

@MainActor @Suite struct WhatAProgramSays {
    /// The failed download says the same, on the same card.
    @Test func aMissingComponentIsSaidOnce() async throws {
        var rally = Demo.rally
        rally.problem = Demo.needsComponent
        var job = Demo.job("c", "Visual C++ 2022", .failed, kind: .component)
        (job.program, job.message) = (rally.id, Demo.downloadFailed)
        let fixture = await Fixture(Demo.library([rally], jobs: [job]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: rally.id)
        try await interface.control(Strings.title(of: .retry))
        #expect(interface.words.contains("Ember Rally needs Visual C++ 2022"))
        #expect(!interface.words.contains(Demo.downloadFailed.title))
        // Without internet the file can come from another computer.
        fixture.desktop.files = ["/d/vc_redist.x64.exe"]
        try await interface.press(Strings.Model.addFile)
        await eventually { fixture.core.calls.contains("dropOn \(rally.id) /d/vc_redist.x64.exe") }
        try await interface.press(Strings.title(of: .retry))
        await eventually { fixture.core.calls.contains("openProgram \(rally.id)") }
        #expect(fixture.core.calls.contains("dismissJob c"), "or it would come up after the message")
    }

    /// Nobody knows whether something is wrong, so it is a question.
    @Test func anEmptyWindowIsNoFault() async throws {
        var rally = Demo.rally
        rally.state = .running
        rally.notResponding = Demo.mayShowNothing(rally.name)
        let fixture = await Fixture(Demo.library([rally]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: rally.id)
        try await interface.waitFor("the question") { interface.words.contains("Does Ember Rally show a picture?") }
        #expect(!interface.words.contains(Strings.Home.notResponding) && !interface.words.contains(Strings.Home.needsAttention))
        #expect(fixture.model.buttons(for: Demo.mayShowNothing("X"), about: .program(rally.id)).map(\.action) == [.tryFix, .copyReport, .showLog])
        #expect(Strings.Home.spoken(rally, now: Demo.now).value == "running")
    }

    /// Steam hung, and the core closes it and opens it again.
    @Test func openingAgainIsSaid() async throws {
        var steam = Demo.steam
        (steam.state, steam.reopening) = (.starting, true)
        let fixture = await Fixture(Demo.library([steam]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: steam.id)
        try await interface.waitFor("the card") { interface.words.contains(Strings.Home.reopening) }
        #expect(interface.words.contains(Strings.Program.reopeningDetail))
        #expect(Strings.Home.spoken(steam, now: Demo.now).value.hasPrefix("opening again"))
    }

    /// It hung again. The question comes up by itself, and each answer makes its own call.
    @Test(arguments: [UiAction.keepWaiting, .openAgain]) func aStartThatDoesNotGoOnIsAsked(answer: UiAction) async throws {
        var steam = Demo.steam
        steam.state = .starting
        let question = Demo.stalled(steam.name, .afterReopening)
        steam.notResponding = question
        let fixture = await Fixture(Demo.library([steam]))
        let interface = Interface(fixture.model)
        fixture.core.send(.problem(program: steam.id, message: question))
        try await interface.waitFor("the question") { interface.words.contains(question.title) }
        #expect(interface.words.contains(Strings.Home.needsAttention) && fixture.model.selection == steam.id)
        #expect(fixture.desktop.actions.contains(.announce(question.title)))
        #expect(Strings.Home.spoken(steam, now: Demo.now).value.hasPrefix("needs attention"))
        #expect(fixture.model.buttons(for: question, about: .program(steam.id)).map(\.action) == question.actions)
        try await interface.press(Strings.title(of: answer))
        let call = answer == .openAgain ? "openAgain" : "keepWaiting"
        await eventually { fixture.core.calls.last == "\(call) \(steam.id)" && fixture.model.program(steam.id)?.notResponding == nil }
        try await interface.waitFor("the card") { !interface.words.contains(Strings.Home.needsAttention) }
    }

    /// It may be there on purpose, so nothing is wrong. But the person can stop it.
    @Test func aProgramWithoutItsWindowIsNoFault() async throws {
        var rally = Demo.rally
        rally.state = .running
        rally.notResponding = Demo.withoutWindow(rally.name)
        let fixture = await Fixture(Demo.library([rally]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: rally.id)
        try await interface.waitFor("the note") { interface.words.contains("Ember Rally is running without a window") }
        #expect(interface.words.contains(Strings.Home.noWindow))
        #expect(!interface.words.contains(Strings.Home.notResponding) && !interface.words.contains(Strings.Home.needsAttention))
        #expect(Strings.Home.spoken(rally, now: Demo.now).value == "no window")
        try await interface.press(Strings.title(of: .stop))
        await eventually { fixture.core.calls.contains { $0.hasPrefix("stop") } }
    }

    @Test func aPartOfTheSetupCanRunAgain() async throws {
        var job = Demo.job("s", "Set-up files", .done, kind: .addition)
        job.program = Demo.rally.id
        job.message = Demo.message("setup-incomplete", "Part of the set-up did not work", "", [.runSetupFiles, .showLog, .dismiss])
        let fixture = await Fixture(Demo.library([Demo.rally], jobs: [job]))
        fixture.model.jobChanged(from: nil, to: job)
        await eventually { fixture.model.failure != nil }
        let failure = try #require(fixture.model.failure)
        #expect(fixture.model.buttons(for: failure).map(\.action).contains(.runSetupFiles))
        await fixture.model.answer(failure, with: .runSetupFiles)
        #expect(fixture.model.sheet == .setupFiles(Demo.rally, Demo.setupFiles))
    }
}

@MainActor @Suite struct WhatCameWithIt {
    @Test func theLikelyOnesRunAndTheProgramOpens() async throws {
        var rally = Demo.rally
        rally.problem = Demo.didNotStart
        let fixture = await Fixture(Demo.library([rally]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: rally.id)
        try await interface.press(Strings.title(of: .runSetupFiles))
        try await interface.press("\(Demo.setupFiles[1].name), \(Demo.setupFiles[1].description)")
        try await interface.press("Run and Try Again")
        await eventually { fixture.model.program(rally.id)?.state == .running }
        #expect(fixture.core.calls.contains("runSetupFiles \(rally.id) \(Demo.setupFiles[0].path)"))
        #expect(fixture.model.program(rally.id)?.problem == nil)
    }

    @Test func aMissingFileComesBeforeWhatCameWithIt() async throws {
        var rally = Demo.rally
        rally.problem = Demo.missingFileWithSetups
        let fixture = await Fixture(Demo.library([rally]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: rally.id)
        _ = try await interface.control("Add the Missing File… openal32.dll")
        let wanted = ["Add the Missing File… openal32.dll", Strings.title(of: .runSetupFiles), Strings.title(of: .copyReport)]
        let shown = interface.elements().map(\.words).filter(wanted.contains)
        #expect(shown == wanted)
    }

    @Test func aScriptIsNeverTickedBeforehand() {
        #expect(Demo.setupFiles.contains { $0.path.hasSuffix(".bat") && !$0.isLikely })
    }

    @Test func theDetailsLeadThereWhenThereIsSomething() async throws {
        var rally = Demo.rally
        rally.setupFiles = 4
        let fixture = await Fixture(Demo.library([rally, Demo.editor]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: Demo.editor.id)
        _ = try await interface.control("\(Strings.LibraryPage.change) \(Strings.LibraryPage.mainFile)")
        #expect(!interface.words.contains(Strings.LibraryPage.setupFiles))
        fixture.model.showDetails(of: rally.id)
        try await interface.press("\(Strings.LibraryPage.run) \(Strings.LibraryPage.setupFiles)")
        await eventually { fixture.model.sheet == .setupFiles(rally, Demo.setupFiles) }
    }
}

@MainActor @Suite struct TheMainProgram {
    @Test func isChosenInTheDetails() async throws {
        let fixture = await Fixture(Demo.library([Demo.rally]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: Demo.rally.id)
        try await interface.press("\(Strings.LibraryPage.change) \(Strings.LibraryPage.mainFile)")
        try await interface.control("Ember.exe, Ember Rally", state: Strings.Add.inUse)
        #expect(!interface.words.contains("unins000.exe"), "helpers wait below")
        try await interface.press("Other files (2)")
        try await interface.control("unins000.exe, Uninstaller")
        try await interface.press("EmberLauncher.exe, Launcher")
        await eventually { fixture.model.program(Demo.rally.id)?.mainFile == "Game/EmberLauncher.exe" }
        #expect(fixture.model.sheet == nil, "one click is the answer")
    }

    @Test func theMessageOfAHelperLeadsThere() async throws {
        var rally = Demo.rally
        rally.problem = Demo.onlyAHelper
        let fixture = await Fixture(Demo.library([rally]))
        await fixture.model.run(.chooseProgram, of: Demo.onlyAHelper, about: .program(rally.id))
        #expect(fixture.model.sheet == .startFile(rally, Demo.startFiles))
        await fixture.model.start(rally, with: "Game/EmberLauncher.exe")
        #expect(fixture.core.calls.contains("openProgram \(rally.id)"), "what the person wanted from the beginning")
    }

    @Test func chosenWithoutAProblemItOpensNothing() async throws {
        let fixture = await Fixture(Demo.library([Demo.rally]))
        await fixture.model.start(Demo.rally, with: "Game/EmberLauncher.exe")
        #expect(!fixture.core.calls.contains("openProgram \(Demo.rally.id)"))
    }

    @Test func anotherFileComesFromItsFolder() async throws {
        let fixture = await Fixture(Demo.library([Demo.rally]))
        await fixture.model.chooseStartFile(of: Demo.rally)
        #expect(fixture.model.program(Demo.rally.id)?.mainFile?.hasSuffix("/drive_c/Programs/Ember Rally/Other.exe") == true)
        fixture.core.refuse("setStartFile", "setting-refused")
        await fixture.model.chooseStartFile(of: Demo.rally)
        #expect(fixture.model.failure?.message.code == "setting-refused")
    }

    @Test func steamAndItsGamesHaveNone() async throws {
        let fixture = await Fixture()
        let interface = Interface(fixture.model)
        for id in [Demo.steam.id, Demo.steamGame.id] {
            fixture.model.showDetails(of: id)
            _ = try await interface.control("\(Strings.Common.showInFinder), \(Strings.LibraryPage.macApp)")
            #expect(!interface.words.contains(Strings.LibraryPage.mainFile))
        }
    }

    @Test func everythingElseItBroughtCanBeSeen() async throws {
        let more = (1...9).map { number in
            var tool = Demo.program("t\(number)", "Tool \(number)", bottle: Demo.rally.bottle)
            tool.shown = false
            return tool
        }
        let fixture = await Fixture(Demo.library([Demo.rally] + more))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: Demo.rally.id)
        _ = try await interface.control("Open Tool 5")
        #expect(!interface.words.contains("Tool 6"))
        try await interface.press("Show All 9")
        _ = try await interface.control("Open Tool 9")
    }

    @Test func anotherOfItsFilesCanBeOpenedOnce() async throws {
        var tool = Demo.program("tool", "Track Tool", bottle: Demo.rally.bottle)
        tool.shown = false
        let fixture = await Fixture(Demo.library([Demo.rally, tool]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: Demo.rally.id)
        try await interface.press(Strings.LibraryPage.otherFile)
        try await interface.press("TrackEditor.exe, Editor")
        await eventually { fixture.core.calls.last?.hasPrefix("openProgram") == true }
        #expect(fixture.core.calls.contains("addStartFile \(Demo.rally.id) Game/TrackEditor.exe"))
        #expect(fixture.model.program(Demo.rally.id)?.mainFile == Demo.rally.mainFile)
        #expect(fixture.model.cards.count == 1, "it stays hidden")
    }

    @Test func eachPlaceHasItsButton() async throws {
        let fixture = await Fixture(Demo.library([Demo.rally]))
        let interface = Interface(fixture.model)
        fixture.model.showDetails(of: Demo.rally.id)
        for place in Demo.places(of: Demo.rally) {
            try await interface.press("\(Strings.Common.showInFinder), \(Strings.LibraryPage.title(of: place.kind, isGame: true))")
            await eventually { fixture.desktop.actions.last == .reveal(place.path) }
        }
    }
}

@Suite struct TheWholeSetup {
    private func fractions(_ steps: [(JobPhase, Double?, String)]) -> [Double] {
        var whole = SetupFraction()
        return steps.map { phase, fraction, detail in
            whole.update(Demo.job("s", Brand.name, phase, kind: .setup, fraction: fraction, detail: detail))
            return whole.fraction
        }
    }

    @Test func neverGoesBack() {
        let shown = fractions([
            (.waiting, nil, ""), (.preparing, nil, "Checking"), (.downloading, nil, ""), (.downloading, 0.5, ""), (.downloading, 1, ""),
            (.preparing, nil, "Checking"), (.preparing, 0, "Unpacking"), (.preparing, 1, "Unpacking"), (.downloading, 0.1, ""),
            (.preparing, 0.2, "Preparing"), (.finishing, nil, "Testing"), (.done, 1, ""),
        ])
        #expect(shown == shown.sorted(), "\(shown)")
        #expect(shown.first == 0 && shown.last == 1)
        #expect(shown[shown.count - 2] < 1, "it is not full before it is done")
    }

    @Test func withoutADownloadTheRestIsAll() {
        #expect(abs(fractions([(.preparing, 1, "Unpacking")])[0] - 0.35) < 0.001)
        #expect(abs(fractions([(.downloading, 1, ""), (.preparing, 1, "Unpacking")])[1] - 0.74) < 0.001)
    }

    @Test func anotherAttemptBeginsAgain() {
        var whole = SetupFraction()
        whole.update(Demo.job("a", "", .downloading, kind: .setup, fraction: 0.9))
        whole.update(Demo.job("b", "", .downloading, kind: .setup, fraction: 0.1))
        #expect(whole.fraction < 0.1)
    }
}
