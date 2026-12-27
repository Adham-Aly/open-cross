import CoreBindings
import Foundation
import SwiftUI
import Testing

@testable import OpenCrossKit

/// Cards of invented programs: "a", and "b+3" for one with three others.
private func cards(_ names: [String]) -> [HomeCard] {
    names.map { name in
        let parts = name.split(separator: "+")
        let id = String(parts[0]), count = parts.count > 1 ? Int(parts[1])! : 0
        return HomeCard(
            id: "card \(id)", lead: .program(Demo.program(id, id)),
            others: (0..<count).map { Demo.program("\(id)\($0)", "\(id)\($0)", bottle: "bottle-\(id)") })
    }
}

/// In the narrowest card, beside the widest buttons that come with it.
@MainActor @Suite struct WordsOnCards {
    @Test func areNeverCut() async {
        var broken = Demo.notepad, openAndBroken = Demo.notepad, stuck = Demo.notepad
        broken.problem = Demo.diskFull
        (openAndBroken.problem, openAndBroken.state) = (Demo.diskFull, .running)
        (stuck.notResponding, stuck.state) = (Demo.notResponding("Notepad++"), .running)
        var asking = Demo.job("a", "Paint", .preparing), locked = asking, quiet = asking
        asking.question = .unclear(name: "Extras.zip")
        locked.question = .password(archive: "Extras.zip", wrong: false)
        quiet.quietMinutes = 30
        let model = await Fixture().model
        for program in [broken, openAndBroken, stuck] {
            check(StatusLine(program: program), beside: ProgramButtons(program: program), in: model)
        }
        for job in [asking, locked, quiet, Demo.job("f", "Paint", .failed), Demo.job("i", "Paint", .installing, fraction: 0.99)] {
            let status = model.status(of: job)
            check(StatusWords(Strings.Add.words(for: status, of: job), sign: status.needsAttention ? .warning : nil), beside: JobButtons(job: job, isProminent: true), in: model)
        }
    }

    private func check(_ status: some View, beside buttons: some View, in model: AppModel) {
        func width(_ view: some View) -> CGFloat { NSHostingView(rootView: view.environment(model).fixedSize()).fittingSize.width }
        let needed = width(status.font(.callout)), free = CardShape.smallestWidth - 2 * 14 - 10 - width(buttons)
        // `StatusText` makes them smaller by a quarter at most.
        #expect(needed * 0.75 <= free, "\(needed) of \(free)")
    }
}

/// A sentence in the head of a sheet makes it higher.
@MainActor @Suite struct WordsInSheets {
    @Test func areNeverCut() {
        func height(_ detail: String) -> CGFloat {
            NSHostingView(rootView: SheetHeader(title: "Ember Rally", detail: detail) { EmptyView() }.frame(width: 380)).fittingSize.height
        }
        let sentence = "It needs rally_core.dll and rally_sound.dll, which are not in its folder. "
        let heights = (1...6).map { height(String(repeating: sentence, count: $0 * 2)) }
        #expect(zip(heights, heights.dropFirst()).allSatisfy { $0 + 25 < $1 }, "\(heights)")
    }
}

@Suite struct CardShapes {
    @Test(arguments: [
        (0.0, 1), (100, 1), (280, 1), (535, 1), (536, 2), (560, 2), (791, 2), (792, 3), (860, 3), (1048, 4), (1400, 5), (2560, 9),
    ]) func asManyColumnsAsFit(width: Double, columns: Int) {
        #expect(CardShape(width: width).columns == columns)
    }

    @Test func theCardsFillTheRow() {
        for width in stride(from: 280.0, through: 3000, by: 7) {
            let shape = CardShape(width: width)
            #expect(abs(shape.width(of: shape.columns) + 2 * CardShape.margin - width) < 0.001, "\(width)")
            #expect(shape.width >= min(CardShape.smallestWidth, width - 2 * CardShape.margin), "\(width)")
        }
    }

    @Test func aWideCardThatDoesNotFitWaits() {
        #expect(CardPlan.rows(spans: [], columns: 3) == [])
        #expect(CardPlan.rows(spans: [1, 1, 1, 1], columns: 3) == [[0, 1, 2], [3]])
        #expect(CardPlan.rows(spans: [1, 1, 2, 1, 1], columns: 3) == [[0, 1, 3], [2, 4]], "the next cards close the gap")
        #expect(CardPlan.rows(spans: [2, 2, 1, 1], columns: 3) == [[0, 2], [1, 3]])
        #expect(CardPlan.rows(spans: [5, 1], columns: 5) == [[0], [1]])
    }

    @Test(arguments: [
        // others, columns: span, visible
        (1, 3, 2, 1), (3, 3, 2, 3), (4, 3, 3, 4), (6, 3, 3, 6), (7, 3, 3, 5), (12, 3, 3, 5), (12, 5, 5, 12), (13, 5, 5, 11), (3, 2, 2, 3),
        (4, 2, 2, 2), (3, 1, 1, 3), (4, 1, 1, 2),
    ])
    func aWellShowsAsManyAsFit(others: Int, columns: Int, span: Int, visible: Int) {
        let shape = CardShape(width: CGFloat(columns) * 256 - 16 + 40)
        #expect(shape.columns == columns)
        let well = CardWell(others: others, isExpanded: false, in: shape)
        #expect(CardWell.span(others: others, isExpanded: false, in: shape) == span)
        #expect(well.visible == visible)
        #expect(!well.isOpen)
        #expect(well.isStacked == (columns == 1))
        #expect(well.isStacked || well.height(others: others) == CardShape.height, "closed, a card is as high as the others")
    }

    @Test func anOpenWellShowsAll() {
        let shape = CardShape(width: 860)
        let well = CardWell(others: 12, isExpanded: true, in: shape)
        #expect(well.isOpen && well.visible == 12 && well.columns == 2)
        #expect(well.height(others: 12) == 6 * CardWell.row + CardWell.fold + 4 * CardWell.inset)
        #expect(!CardWell(others: 3, isExpanded: true, in: shape).isOpen, "there is nothing more to show")
    }
}

@Suite struct CardPlans {
    @Test func everythingHasItsPlace() throws {
        // a b+3 / c d e / add
        let plan = CardPlan(cards(["a", "b+3", "c", "d", "e"]), width: 860)
        #expect(plan.places.map(\.id) == ["card a", "card b", "card c", "card d", "card e", HomeTarget.add])
        #expect(plan.targets.map(\.id) == ["a", "b", "b0", "b1", "b2", "c", "d", "e", HomeTarget.add])
        #expect(plan.places.map(\.frame.minY) == [12, 12, 228, 228, 228, 444])
        #expect(plan.height == 444 + 200 + CardShape.margin)
        #expect(plan.places.allSatisfy { $0.frame.minX >= CardShape.margin && $0.frame.maxX <= 860 - CardShape.margin + 0.001 })
        let wide = plan.places[1].frame
        #expect(plan.targets[1...4].allSatisfy { wide.contains($0.frame) })
        for (index, target) in plan.targets.enumerated() {
            #expect(!plan.targets.dropFirst(index + 1).contains { $0.frame.insetBy(dx: 1, dy: 1).intersects(target.frame) }, "\(target.id)")
        }
        #expect(CardPlan(cards(["a"]), hasAdd: false, width: 860).targets.map(\.id) == ["a"])
        #expect(CardPlan([], width: 860).targets.map(\.id) == [HomeTarget.add])
    }

    @Test func fewRowsStandInTheMiddle() throws {
        for (card, rows) in [("b+1", ["b0"]), ("b+2", ["b0", "b1"]), ("b+3", ["b0", "b1", "b2"])] {
            let plan = CardPlan(cards([card]), width: 860)
            let middles = try rows.map { try #require(plan.target($0)).frame.midY }
            #expect(middles.reduce(0, +) / CGFloat(rows.count) == plan.places[0].frame.midY, "\(card)")
        }
    }

    @Test func theLeftPartOfAWideCardIsACard() throws {
        let plan = CardPlan(cards(["b+3", "c", "d"]), width: 860)
        #expect(plan.target("b")?.frame == CGRect(x: 20, y: 12, width: plan.shape.width, height: CardShape.height))
    }

    @Test func aStackedCardIsAsHighAsItsRows() throws {
        let plan = CardPlan(cards(["b+2", "c"]), width: 280)
        #expect(plan.shape.columns == 1)
        #expect(plan.places[0].frame.height == 200 + 2 * CardWell.row + 3 * CardWell.inset)
        #expect(plan.places[1].frame.minY == plan.places[0].frame.maxY + CardShape.gap)
        #expect(plan.targets.dropFirst().prefix(2).allSatisfy { $0.frame.minY >= 212 && plan.places[0].frame.contains($0.frame) })
    }

    @Test func moreAndFewer() throws {
        let many = cards(["b+12"])
        let closed = CardPlan(many, width: 860)
        #expect(closed.targets.map(\.id) == ["b", "b0", "b1", "b2", "b3", "b4", "more of card b", HomeTarget.add])
        #expect(closed.firstHidden(behind: "more of card b") == "b5")
        #expect(closed.firstHidden(behind: "b") == nil)
        #expect(closed.cardHiding("b11") == "card b")
        #expect(closed.cardHiding("b4") == nil)
        let open = CardPlan(many, expanded: ["card b"], width: 860)
        #expect(open.targets.map(\.id).suffix(3) == ["b11", "fewer of card b", HomeTarget.add])
        #expect(open.cardHiding("b11") == nil)
        #expect(open.places[0].frame.contains(try #require(open.target("fewer of card b")).frame))
    }

    @Test func aDropFindsItsProgram() {
        var all = cards(["a", "b+3"])
        all.insert(HomeCard(id: "j", lead: .job(Demo.job("j", "Paint", .installing))), at: 0)
        // j a / b+3 / add
        let plan = CardPlan(all, width: RootView.minimumSize.width)
        func program(_ id: String) -> String? {
            plan.target(id).flatMap { plan.program(at: CGPoint(x: $0.frame.midX, y: $0.frame.midY)) }
        }
        #expect(["j", "a", "b", "b0", "b2", HomeTarget.add].map(program) == [nil, "a", "b", "b0", "b2", nil])
        let wide = plan.places[2].frame
        #expect(plan.target("b1")?.frame.midY == wide.midY, "three rows fill the well")
        #expect(plan.program(at: CGPoint(x: wide.maxX - 2, y: wide.maxY - 2)) == "b", "the edge of the well belongs to the card")
        #expect(plan.program(at: CGPoint(x: 5, y: 5)) == nil)
    }
}

@Suite struct CardMoves {
    /// Three columns: a b+3 / c d e / f+12 / add
    private let plan = CardPlan(cards(["a", "b+3", "c", "d", "e", "f+12"]), width: 860)

    private func move(_ id: String?, _ direction: CardMove.Direction) -> String? {
        let index = id.flatMap { id in plan.targets.firstIndex { $0.id == id } }
        return CardMove.next(from: index, direction, among: plan.targets.map(\.frame)).map { plan.targets[$0].id }
    }

    @Test func arrowKeysGoByWhatIsSeen() {
        #expect(move("a", .right) == "b")
        #expect(move("b", .left) == "a")
        #expect(move("b", .right) == "b1", "the row at the same height")
        #expect(move("b1", .left) == "b")
        #expect(move("b0", .down) == "b1")
        #expect(move("b2", .up) == "b1")
        #expect(move("b0", .up) == "b0")
        #expect(move("a", .down) == "c")
        #expect(move("b", .down) == "d")
        #expect(move("b2", .down) == "e")
        #expect(move("e", .up) == "b2")
        #expect(move("d", .up) == "b")
        #expect(move("b1", .right) == "b2", "at the end of a row it goes on in reading order")
        #expect(move("c", .left) == "b2")
        #expect(move("e", .right) == "f")
        #expect(move("a", .left) == "a")
        #expect(move("a", .up) == "a")
        #expect(move("f0", .right) == "f1", "two rows beside each other")
        #expect(move("f1", .down) == "f3")
        #expect(move("f4", .right) == "more of card f")
        #expect(move("more of card f", .left) == "f4")
        #expect(move("f", .down) == HomeTarget.add)
        #expect(move(HomeTarget.add, .right) == HomeTarget.add)
        #expect(move(HomeTarget.add, .down) == HomeTarget.add)
        #expect(move(HomeTarget.add, .up) == "f")
    }

    @Test func withoutASelectionEveryKeyStartsAtTheFirstCard() {
        for direction in [CardMove.Direction.up, .down, .left, .right] {
            #expect(move(nil, direction) == "a")
            #expect(CardMove.next(from: 99, direction, among: plan.targets.map(\.frame)) == 0)
            #expect(CardMove.next(from: nil, direction, among: []) == nil)
        }
    }

    /// Whatever the width, everything can be reached with the arrow keys and nothing leads nowhere.
    @Test(arguments: [280.0, 580, 860, 1100, 1400, 2560]) func everythingCanBeReached(width: Double) {
        let plan = CardPlan(cards(["a", "b+3", "c", "f+12", "d", "e+1", "g"]), expanded: width > 1000 ? ["card f"] : [], width: width)
        let frames = plan.targets.map(\.frame)
        var seen: Set<Int> = [0], waiting = [0]
        while let from = waiting.popLast() {
            for direction in [CardMove.Direction.up, .down, .left, .right] {
                if let next = CardMove.next(from: from, direction, among: frames), seen.insert(next).inserted { waiting.append(next) }
            }
        }
        #expect(seen.count == frames.count, "\(plan.targets.indices.filter { !seen.contains($0) }.map { plan.targets[$0].id })")
    }
}

@Suite struct Orders {
    private func ids(_ order: HomeOrder, _ library: Library) -> [[String]] {
        order.cards(of: library).map { [$0.target] + $0.others.map(\.id) }
    }

    private func used(_ id: String, _ seconds: UInt64, _ change: (inout ProgramView) -> Void = { _ in }) -> ProgramView {
        var program = Demo.program(id, id, lastOpened: seconds)
        change(&program)
        return program
    }

    @Test func oneCardForEverythingInstalledTogether() {
        var order = HomeOrder()
        let tool = Demo.program("tool", "Tool", bottle: "bottle-a", lastOpened: 90)
        let library = Demo.library([tool, used("a", 10), used("b", 50)])
        order.update(library, keepingPlaces: true)
        #expect(ids(order, library) == [["a", "tool"], ["b"]], "it stands where the last used of them would, under the name of the main one")
        #expect(order.cards(of: library)[0].id == "bottle-a")
    }

    @Test func withoutTheirMainProgramTheOthersStandAlone() {
        var order = HomeOrder()
        let games = ["x", "y"].map { Demo.program($0, $0, bottle: "bottle-steam") }
        let library = Demo.library(games)
        order.update(library, keepingPlaces: false)
        #expect(ids(order, library) == [["x"], ["y"]])
    }

    @Test func runningFirstThenTheLastUsedThenByName() {
        var order = HomeOrder()
        let library = Demo.library([
            Demo.program("n10", "Game 10"), Demo.program("n9", "Game 9"), used("old", 5), used("late", 50), used("runs", 1) { $0.state = .running },
        ])
        order.update(library, keepingPlaces: true)
        #expect(ids(order, library).map { $0[0] } == ["runs", "late", "old", "n9", "n10"])
    }

    @Test func nothingMovesWhileTheWindowIsInFront() {
        var order = HomeOrder()
        var library = Demo.library([used("a", 30), used("b", 20), used("c", 10)])
        order.update(library, keepingPlaces: true)
        library.programs[2].state = .running
        library.programs[2].lastOpened = 99
        order.update(library, keepingPlaces: true)
        #expect(ids(order, library) == [["a"], ["b"], ["c"]])
        order.update(library, keepingPlaces: false)
        #expect(ids(order, library) == [["c"], ["a"], ["b"]])
        library.programs.remove(at: 0)
        order.update(library, keepingPlaces: true)
        #expect(ids(order, library) == [["c"], ["b"]])
    }

    @Test func aJobBecomesItsProgramInPlace() {
        var order = HomeOrder()
        var job = Demo.job("j", "Paint", .installing)
        var library = Demo.library([used("a", 30)], jobs: [job])
        order.update(library, keepingPlaces: true)
        #expect(ids(order, library) == [["j"], ["a"]])
        let second = Demo.job("k", "Video", .waiting)
        library.jobs.append(second)
        order.update(library, keepingPlaces: true)
        #expect(ids(order, library) == [["j"], ["k"], ["a"]], "a new job comes after the others")

        job.phase = .done
        job.added = ["paint", "paint-help"]
        library.jobs[0] = job
        library.programs += [Demo.program("paint", "Paint"), Demo.program("paint-help", "Paint Help", bottle: "bottle-paint")]
        order.update(library, keepingPlaces: true)
        #expect(ids(order, library) == [["paint", "paint-help"], ["k"], ["a"]])
        #expect(order.cards(of: library)[0].id == "j", "the same view goes on")

        // Read again without the job, as after the next start of something else.
        library.jobs = [second]
        order.update(library, keepingPlaces: true)
        #expect(order.cards(of: library).map(\.id) == ["j", "k", "bottle-a"])
    }

    @Test func aProgramAddedToABottleJoinsItsCard() {
        var order = HomeOrder()
        var library = Demo.library([used("a", 30), used("b", 20)], jobs: [Demo.job("j", "Expansion", .installing)])
        order.update(library, keepingPlaces: true)
        library.jobs[0].phase = .done
        library.jobs[0].added = ["b2"]
        library.programs.append(Demo.program("b2", "Editor", bottle: "bottle-b"))
        order.update(library, keepingPlaces: true)
        #expect(ids(order, library) == [["a"], ["b", "b2"]])
    }

    @Test func aNewProgramIsAsRecentAsOneJustOpened() {
        var order = HomeOrder()
        var library = Demo.library([used("a", 30), used("b", 20)])
        order.update(library, keepingPlaces: true)
        library.programs.append(Demo.program("new", "New"))
        order.update(library, keepingPlaces: true)
        #expect(ids(order, library) == [["new"], ["a"], ["b"]])
        order.update(library, keepingPlaces: false)
        #expect(ids(order, library) == [["new"], ["a"], ["b"]])
    }

    @Test func searchingGivesEveryProgramItsOwnCard() {
        var order = HomeOrder()
        let library = Demo.library(Demo.steam(games: 3) + [Demo.lantern], jobs: [Demo.job("j", "Moonbase Setup", .installing)])
        order.update(library, keepingPlaces: true)
        #expect(order.found("MOON", in: library).map(\.target) == ["j", "steam-2"])
        #expect(order.found("steam", in: library).map(\.others) == [[]])
    }
}

@Suite struct Palettes {
    /// Equal parts of these colours.
    private func palette(_ colours: [[UInt8]]) -> Palette { Palette(pixels: colours.flatMap { colour in Array(repeating: colour, count: 40).flatMap(\.self) }) }

    @Test func greyIconsGetGreyCards() {
        #expect(palette([]) == .neutral)
        #expect(palette([[0, 0, 0, 0]]) == .neutral)
        #expect(palette([[255, 255, 255, 255], [90, 90, 90, 255], [0, 0, 0, 255]]) == .neutral)
        #expect(palette([[0, 255, 0, 20]]) == .neutral, "nearly transparent")
    }

    @Test func oneHueGetsANeighbour() {
        let blue = palette([[20, 90, 230, 255], [255, 255, 255, 255]])
        #expect((250...270).contains(blue.first.hue))
        #expect(blue.second.hue == blue.first.hue + 28)
        let yellow = palette([[250, 200, 20, 255]])
        #expect((80...100).contains(yellow.first.hue))
        #expect(yellow.second.hue < yellow.first.hue, "towards red")
    }

    @Test func twoHuesAreBothKept() {
        let both = palette([[230, 40, 40, 255], [230, 40, 40, 255], [30, 160, 60, 255]])
        #expect((15...45).contains(both.first.hue))
        #expect((135...165).contains(both.second.hue))
        let faint = palette([[115, 20, 20, 128], [115, 20, 20, 128], [15, 80, 30, 128]])
        #expect(faint.first.hue == both.first.hue, "premultiplied colours are the same colours")
    }
}
