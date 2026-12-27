import CoreBindings
import Foundation
import Testing

@testable import OpenCrossKit

/// The copies of a program's saves from before an update, and bringing them back.
@MainActor @Suite struct EarlierSavesOfAProgram {
    private func fixture(_ copies: [EarlierSaves] = [Demo.savesBeforeUpdate], _ change: (inout ProgramView) -> Void = { _ in }) async -> Fixture {
        var rally = Demo.rally
        rally.earlierSaves = copies
        change(&rally)
        let fixture = await Fixture(Demo.library([rally, Demo.lantern]))
        fixture.model.showDetails(of: rally.id)
        return fixture
    }
    private var later: EarlierSaves { Demo.laterSaves }
    private var before: EarlierSaves { Demo.savesBeforeUpdate }

    @Test func areOfferedOnlyWhereThereAreAny() async throws {
        let fixture = await fixture()
        let model = fixture.model, interface = Interface(model)
        try await interface.waitFor("the row") { interface.words.contains("Saves from before the macOS update") }
        #expect(model.canRun(.earlierSaves, on: try #require(model.program(Demo.rally.id))))
        #expect(!model.canRun(.earlierSaves, on: Demo.lantern))
        model.selection = Demo.lantern.id
        try await interface.waitFor("the other program") { !interface.words.contains("Saves from before the macOS update") }
    }

    @Test func areSaidInWords() {
        typealias Words = Strings.EarlierSaves
        var app = before
        app.kind = .beforeAppUpdate
        #expect(Words.command([before]) == "Bring Back Saves from Before the macOS Update…")
        #expect(Words.command([app]) == "Bring Back Saves from Before the \(Brand.name) Update…")
        #expect(Words.command([later]) == Words.command([later, before]) && Words.command([]) == "Bring Back Earlier Saves…")
        #expect(Words.rowDetail([later, before], now: Demo.now) == "2 copies · 4.7\u{A0}MB")
        #expect(Words.areLarge(1, of: Demo.rally, shared: false).hasSuffix("once the program has opened three times without trouble."))
        #expect(Words.areLarge(2, of: Demo.rally, shared: true).hasSuffix("once every program on this card has opened three times without trouble."))
        #expect(Words.areLarge(1, of: Demo.steam, shared: true).hasSuffix("once Steam has opened three times without trouble."))
        #expect(Words.notDoneDetail(Demo.message("bad-data", "x", "This copy is damaged.", [])) == "This copy is damaged. Nothing was changed.")
        let full = Demo.message("disk-full", "There is not enough space", "Free up some space, then try again.", [])
        #expect(Words.notDoneDetail(full) == "There is not enough space. Free up some space, then try again. Nothing was changed.")
    }

    /// The way back to the saves one had, and never the ones the program has now.
    @Test func suggestsTheNewestThatIsNotInUse() {
        func used(_ copy: EarlierSaves) -> EarlierSaves {
            var copy = copy
            copy.broughtBack = true
            return copy
        }
        #expect([later, used(before)].suggested == later)
        #expect([used(later), before].suggested == before)
        #expect([used(before)].suggested == used(before))
        #expect([EarlierSaves]().suggested == nil)
    }

    @Test func comeBackAndCanBeChangedAgain() async throws {
        let fixture = await fixture()
        let model = fixture.model, interface = Interface(model), id = Demo.rally.id
        await model.run(.earlierSaves, on: try #require(model.program(id)))
        try await interface.press(Strings.EarlierSaves.accept)
        await eventually { model.sheet == nil && model.note != nil }
        #expect(fixture.core.calls == ["startup", "bringEarlierSavesBack \(id) before"], "the core stops the program itself")
        #expect(model.note?.text.hasPrefix("The saves of Ember Rally from before the macOS update are back.") == true)
        let copies = try #require(model.program(id)).earlierSaves
        #expect(copies.map(\.id) == ["later", "before"] && copies.suggested?.id == "later")
        try await interface.waitFor("both") { interface.words.contains("2 copies") }

        await model.bringEarlierSavesBack(copies[0], to: Demo.rally)
        #expect(model.note?.text.contains("from \(Format.dayAndTime(later.from)) are back.") == true)
        #expect(model.program(id)?.earlierSaves.count == 2, "the same saves are not copied twice")
        #expect(model.program(id)?.earlierSaves.suggested?.id == "before")
    }

    @Test func areNotTouchedByCancel() async throws {
        let fixture = await fixture { $0.state = .running }
        let model = fixture.model, interface = Interface(model)
        await model.run(.earlierSaves, on: try #require(model.program(Demo.rally.id)))
        try await interface.waitFor("the warning") { interface.words.contains("is open and will be closed first") }
        try await interface.press(Strings.Common.cancel)
        #expect(model.sheet == nil && fixture.core.calls == ["startup"])
    }

    @Test(arguments: [("disk-full", "The saves were not brought back"), ("did-not-stop", "did-not-stop"), ("settings-not-saved", "settings-not-saved")])
    func aFailureIsToldAndCanBeTriedAgain(code: String, title: String) async throws {
        let fixture = await fixture()
        let model = fixture.model
        fixture.core.refuse("bringEarlierSavesBack", code, actions: [.retry])
        await model.bringEarlierSavesBack(before, to: Demo.rally)
        let failure = try #require(model.failure)
        #expect(failure.message.title == title && model.sheet == nil && model.note == nil)
        #expect(failure.message.body.hasSuffix("Nothing was changed.") == (code == "disk-full"))
        await model.answer(failure, with: .retry)
        #expect(model.failure == nil && model.note != nil && model.program(Demo.rally.id)?.earlierSaves.count == 2)
    }
}
