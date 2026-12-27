import CoreBindings
import SwiftUI

/// How wide the cards are and how many stand in a row.
struct CardShape: Equatable {
    static let gap: CGFloat = 16
    static let margin: CGFloat = 20
    static let top: CGFloat = 12
    static let height: CGFloat = 200
    static let smallestWidth: CGFloat = 240
    static let corner: CGFloat = 20
    static let icon: CGFloat = 92

    let columns: Int
    let width: CGFloat

    init(width available: CGFloat) {
        let inner = max(available - 2 * Self.margin, 0)
        columns = max(1, Int((inner + Self.gap) / (Self.smallestWidth + Self.gap)))
        width = max(0, (inner - CGFloat(columns - 1) * Self.gap) / CGFloat(columns))
    }

    /// Of a card over several columns.
    func width(of span: Int) -> CGFloat { CGFloat(span) * width + CGFloat(span - 1) * Self.gap }
}

/// The part of a wide card that holds the other programs. Each has a row.
struct CardWell: Equatable {
    static let row: CGFloat = 56
    static let fold: CGFloat = 40
    /// Around the well, and in it around the rows.
    static let inset: CGFloat = 8

    let columns: Int
    /// The first of the others. The rest is behind "7 More".
    let visible: Int
    /// Shows all of more than there is room for, and can be made small again.
    let isOpen: Bool
    /// Under the card instead of beside it, where the window has room for one column only.
    let isStacked: Bool

    /// The columns of the whole card. Three programs stand under each other beside the one that brought them.
    static func span(others count: Int, isExpanded: Bool, in shape: CardShape) -> Int {
        let span = min(shape.columns, 1 + (count + 2) / 3)
        return isExpanded && count > room(beside: span) ? shape.columns : span
    }

    private static func room(beside span: Int) -> Int { max(1, span - 1) * 3 }

    init(others count: Int, isExpanded: Bool, in shape: CardShape) {
        let span = min(shape.columns, 1 + (count + 2) / 3)
        let room = Self.room(beside: span)
        isOpen = isExpanded && count > room
        columns = max(1, Self.span(others: count, isExpanded: isExpanded, in: shape) - 1)
        visible = isOpen || count <= room ? count : room - 1
        isStacked = span == 1
    }

    private func rows(of count: Int) -> Int { (count + columns - 1) / columns }

    /// One or two rows stand in the middle.
    func spaceAbove(others count: Int) -> CGFloat { isStacked ? 0 : max(0, CGFloat(3 - rows(of: count)) * Self.row / 2) }

    /// Of the well with what is around it.
    func height(others count: Int) -> CGFloat {
        let content = CGFloat(rows(of: visible < count ? visible + 1 : count)) * Self.row + (isOpen ? Self.fold : 0) + 4 * Self.inset
        return isStacked ? content - Self.inset : max(content, CardShape.height)
    }
}

/// The place of everything on the page, worked out before anything is drawn. The views, the arrow keys, dropped files and scrolling
/// all go by it, so they always agree, and only what can be seen has to be built.
struct CardPlan {
    struct Place: Identifiable {
        enum Content {
            case card(HomeCard, CardWell?)
            case add
        }

        let content: Content
        let frame: CGRect
        var id: String {
            switch content {
            case .card(let card, _): card.id
            case .add: HomeTarget.add
            }
        }
    }

    /// Something that can be selected.
    struct Target {
        let id: String
        let frame: CGRect
        /// The card, or its row in a well.
        var program: ProgramView.ID?
    }

    let shape: CardShape
    let places: [Place]
    let height: CGFloat
    /// In reading order.
    let targets: [Target]

    init(_ cards: [HomeCard], expanded: Set<HomeCard.ID> = [], hasAdd: Bool = true, width: CGFloat) {
        let shape = CardShape(width: width)
        var contents = cards.map { card in
            Place.Content.card(
                card,
                card.others.isEmpty ? nil : CardWell(others: card.others.count, isExpanded: expanded.contains(card.id), in: shape))
        }
        if hasAdd { contents.append(.add) }
        let spans = contents.map { content in
            guard case .card(let card, .some) = content else { return 1 }
            return CardWell.span(others: card.others.count, isExpanded: expanded.contains(card.id), in: shape)
        }
        var places: [Place] = [], targets: [Target] = []
        var y = CardShape.top
        for row in Self.rows(spans: spans, columns: shape.columns) {
            var x = CardShape.margin, tallest = CardShape.height
            for index in row {
                let width = shape.width(of: spans[index])
                let place = Place(
                    content: contents[index], frame: CGRect(x: x, y: y, width: width, height: Self.height(of: contents[index])))
                places.append(place)
                targets += Self.targets(in: place, shape: shape)
                x += width + CardShape.gap
                tallest = max(tallest, place.frame.height)
            }
            y += tallest + CardShape.gap
        }
        self.shape = shape
        self.places = places
        self.targets = targets
        height = y - CardShape.gap + CardShape.margin
    }

    /// Fills rows in order. A wide card that does not fit any more waits for the next row, and the cards after it close the gap.
    static func rows(spans: [Int], columns: Int) -> [[Int]] {
        var waiting = Array(spans.indices), rows: [[Int]] = []
        while !waiting.isEmpty {
            var row: [Int] = [], free = columns
            waiting.removeAll { index in
                guard spans[index] <= free else { return false }
                free -= spans[index]
                row.append(index)
                return true
            }
            rows.append(row)
        }
        return rows
    }

    private static func height(of content: Place.Content) -> CGFloat {
        guard case .card(let card, let well?) = content else { return CardShape.height }
        let height = well.height(others: card.others.count)
        return well.isStacked ? CardShape.height + height : height
    }

    private static func targets(in place: Place, shape: CardShape) -> [Target] {
        guard case .card(let card, let well) = place.content else { return [Target(id: HomeTarget.add, frame: place.frame)] }
        var program: ProgramView.ID?
        if case .program(let lead) = card.lead { program = lead.id }
        var frame = place.frame
        guard let well else { return [Target(id: card.target, frame: frame, program: program)] }
        // A wide card counts with its left part only, which is a card like any other.
        frame.size = CGSize(width: shape.width, height: CardShape.height)
        let inset = 2 * CardWell.inset
        let first = well.isStacked
            ? CGPoint(x: frame.minX + inset, y: frame.maxY + CardWell.inset)
            : CGPoint(x: frame.maxX + CardWell.inset, y: frame.minY + inset + well.spaceAbove(others: card.others.count))
        let gaps = CGFloat(well.columns - 1) * CardWell.inset
        let width = (place.frame.maxX - inset - first.x - gaps) / CGFloat(well.columns)
        func row(_ index: Int) -> CGRect {
            CGRect(
                x: first.x + CGFloat(index % well.columns) * (width + CardWell.inset), y: first.y + CGFloat(index / well.columns) * CardWell.row,
                width: width, height: CardWell.row)
        }
        var targets = [Target(id: card.target, frame: frame, program: program)]
        targets += card.others.prefix(well.visible).enumerated().map { Target(id: $1.id, frame: row($0), program: $1.id) }
        if well.visible < card.others.count { targets.append(Target(id: HomeTarget.more(of: card.id), frame: row(well.visible))) }
        if well.isOpen {
            let below = row(card.others.count - 1).maxY
            targets.append(
                Target(
                    id: HomeTarget.fewer(of: card.id),
                    frame: CGRect(x: first.x, y: below, width: place.frame.maxX - inset - first.x, height: CardWell.fold)))
        }
        return targets
    }

    func target(_ id: String) -> Target? { targets.first { $0.id == id } }

    /// The program that takes a file dropped here. Beside its rows a wide card is the program on its left.
    func program(at point: CGPoint) -> ProgramView.ID? {
        if let program = targets.first(where: { $0.program != nil && $0.frame.contains(point) })?.program { return program }
        guard case .card(let card, _)? = places.first(where: { $0.frame.contains(point) })?.content, case .program(let lead) = card.lead
        else { return nil }
        return lead.id
    }

    /// The program that "7 More" stands for first.
    func firstHidden(behind target: String) -> ProgramView.ID? {
        for place in places {
            if case .card(let card, let well?) = place.content, HomeTarget.more(of: card.id) == target { return card.others[well.visible].id }
        }
        return nil
    }

    /// The card that keeps this program behind "7 More".
    func cardHiding(_ program: ProgramView.ID) -> HomeCard.ID? {
        for place in places {
            if case .card(let card, let well?) = place.content, card.others.dropFirst(well.visible).contains(where: { $0.id == program }) {
                return card.id
            }
        }
        return nil
    }
}
