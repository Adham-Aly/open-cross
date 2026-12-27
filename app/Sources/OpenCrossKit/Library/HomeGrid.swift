import CoreBindings
import SwiftUI

/// The cards. The page takes the keyboard as a whole; the arrow keys move the selection in it.
struct HomeGrid: View {
    @Environment(AppModel.self) private var model
    @Environment(\.captureStyle) private var captureStyle
    @Environment(\.accessibilityReduceMotion) private var reducesMotion
    @FocusState private var isFocused: Bool
    @State private var position = ScrollPosition()
    @State private var scroll = ScrollState()
    /// How far the page is scrolled, in steps of `Self.step`: only then new cards are built.
    @State private var step = 0
    @State private var hasSize = false
    @State private var typing = Typing()

    var body: some View {
        let cards = model.cards
        if cards.isEmpty, !model.searchText.isEmpty {
            ContentUnavailableView(Strings.LibraryPage.noResults(model.search), systemImage: "magnifyingglass")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .modifier(LibraryDrop())
        } else {
            GeometryReader { window in
                page(CardPlan(cards, expanded: model.expanded, hasAdd: model.searchText.isEmpty, width: window.size.width), size: window.size)
            }
        }
    }

    private func page(_ plan: CardPlan, size: CGSize) -> some View {
        ScrollView {
            field(plan, size: size)
                .frame(maxWidth: .infinity, minHeight: size.height, alignment: .topLeading)
                .background { Color.clear.contentShape(.rect).onTapGesture { model.selection = nil } }
                .onGeometryChange(for: CGFloat.self) { $0.frame(in: .named(LibraryDrop.space)).minY } action: { top in
                    scroll.top = -top
                    let now = Int(max(-top, 0) / Self.step(in: plan.shape))
                    if step != now { step = now }
                }
                // Inside `capturable`, which says again whether the window is in front.
                .modifier(SelectionEmphasis(hasKeyboard: isFocused || model.isSearching || captureStyle != nil))
                .capturable()
        }
        .scrollPosition($position)
        .modifier(LibraryDrop(target: { [scroll] in plan.program(at: CGPoint(x: $0.x, y: $0.y + scroll.top)) }))
        .scrollEdgeEffectStyle(.soft, for: .top)
        .task {
            // A window that is being made gets its size a moment later.
            hasSize = true
            // The arrow keys work at once. `defaultFocus` leaves the keyboard to the window. When the cards come back during
            // a search, the search field keeps it.
            if !model.isSearching { isFocused = true }
        }
        .onChange(of: Revealed(selection: model.selection, columns: plan.shape.columns, hasSize: hasSize)) { _, now in
            if now.hasSize { reveal(now.selection, in: plan, height: size.height) }
        }
        .onChange(of: model.isSearching) { if !$1 { takeKeyboardBack() } }
        .focusable(interactions: .edit)
        .focused($isFocused)
        .focusEffectDisabled()
        .onKeyPress(phases: [.down, .repeat]) { handle($0, plan) ? .handled : .ignored }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Strings.LibraryPage.grid)
    }

    private struct Revealed: Equatable {
        let selection: String?
        /// With other columns it stands elsewhere.
        let columns: Int
        let hasSize: Bool
    }

    private static let row = CardShape.height + CardShape.gap
    /// One for each card of a row, so that a new row comes card by card and no frame has to build all of it.
    private static func step(in shape: CardShape) -> CGFloat { row / CGFloat(shape.columns) }

    private func field(_ plan: CardPlan, size: CGSize) -> some View {
        let step = Self.step(in: plan.shape), top = step * CGFloat(self.step)
        let seen = plan.places.enumerated().filter { index, place in
            let turn = CGFloat(index % plan.shape.columns) * step
            return place.frame.maxY - turn >= top - Self.row && place.frame.minY - turn <= top + size.height + Self.row
        }
        return CardField(size: CGSize(width: size.width, height: plan.height)) {
            ForEach(seen.map(\.element)) { place in
                view(of: place, shape: plan.shape)
                    .layoutValue(key: CardField.Frame.self, value: place.frame)
                    .transition(reducesMotion ? .opacity : .scale(scale: 0.94).combined(with: .opacity))
            }
        }
        .animation(reducesMotion ? .easeInOut(duration: 0.15) : .smooth(duration: 0.35), value: Arrangement(plan))
    }

    /// What moves cards. The width of the window does not: they follow it at once.
    private struct Arrangement: Equatable {
        let ids: [String]
        let heights: [CGFloat]
        let columns: Int

        init(_ plan: CardPlan) {
            ids = plan.places.map(\.id)
            heights = plan.places.map(\.frame.height)
            columns = plan.shape.columns
        }
    }

    @ViewBuilder private func view(of place: CardPlan.Place, shape: CardShape) -> some View {
        let selection = model.selection
        switch place.content {
        case .card(let card, let well):
            let isMine = selection == card.target || well != nil && card.contains(selection)
            CardView(card: card, well: well, width: shape.width, selection: isMine ? selection : nil)
        case .add: AddCard(isSelected: selection == HomeTarget.add)
        }
    }

    // MARK: Selection

    /// What gets selected comes into sight, with a little room around it.
    private func reveal(_ selection: String?, in plan: CardPlan, height: CGFloat) {
        guard let selection else { return }
        if let card = plan.cardHiding(selection) {
            // The new plan calls this again.
            model.expanded.insert(card)
        }
        guard let frame = plan.target(selection)?.frame else { return }
        let top = scroll.top
        let wanted: CGFloat
        if frame.minY - CardShape.gap < top {
            wanted = max(frame.minY - CardShape.gap, 0)
        } else if frame.maxY + CardShape.gap > top + height {
            wanted = frame.maxY + CardShape.gap - height
        } else {
            return
        }
        withAnimation(reducesMotion ? nil : .smooth(duration: 0.2)) { position.scrollTo(y: wanted) }
    }

    // MARK: Keys

    /// Escape in the search field leaves the keyboard to the window, where the arrow keys do nothing. The Tab key gives it to
    /// another control, which keeps it.
    private func takeKeyboardBack() {
        Task {
            if let window = NSApp.keyWindow, window.firstResponder !== window { return }
            isFocused = true
        }
    }

    private func handle(_ press: KeyPress, _ plan: CardPlan) -> Bool {
        // Arrow keys count as keys of the number pad.
        guard press.modifiers.isDisjoint(with: [.command, .option, .control]) else { return false }
        let direction: CardMove.Direction
        switch press.key {
        case .upArrow: direction = .up
        case .downArrow: direction = .down
        case .leftArrow: direction = .left
        case .rightArrow: direction = .right
        case .return: return press.phase == .down && pressSelection(in: plan)
        case .escape:
            guard model.showsDetails else { return false }
            model.showsDetails = false
            return true
        case .space:
            if press.phase == .down { model.showsDetails.toggle() }
            return true
        default: return type(press.characters)
        }
        let index = model.selection.flatMap { id in plan.targets.firstIndex { $0.id == id } }
        if let next = CardMove.next(from: index, direction, among: plan.targets.map(\.frame)) { model.selection = plan.targets[next].id }
        return true
    }

    private func pressSelection(in plan: CardPlan) -> Bool {
        // What a search does not show must not start.
        guard let selection = model.selection, plan.target(selection) != nil else { return false }
        if let hidden = plan.firstHidden(behind: selection) {
            model.selection = hidden
        } else {
            Task { await model.press(selection) }
        }
        return true
    }

    private func type(_ characters: String) -> Bool {
        guard let first = characters.first, first.isLetter || first.isNumber else { return false }
        model.select(startingWith: typing.add(characters))
        return true
    }
}

/// While a file is held over a card, only that card stands out.
private struct SelectionEmphasis: ViewModifier {
    @Environment(\.appearsActive) private var appearsActive
    @Environment(\.dropAction) private var dropAction
    let hasKeyboard: Bool

    func body(content: Content) -> some View {
        content.environment(\.isSelectionEmphasised, hasKeyboard && appearsActive && dropAction == nil)
    }
}

/// Letters typed quickly one after another are one name.
@MainActor private final class Typing {
    private var letters = ""
    private var last = ContinuousClock.now

    func add(_ characters: String) -> String {
        letters = last.duration(to: .now) < .seconds(1) ? letters + characters : characters
        last = .now
        return letters
    }
}

/// How far the page is scrolled. Not observed: it changes with every step.
@MainActor private final class ScrollState {
    var top: CGFloat = 0
}

/// Puts every card where the plan has it.
private struct CardField: Layout {
    struct Frame: LayoutValueKey { static let defaultValue = CGRect.zero }

    let size: CGSize

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { size }

    // Nobody lines up with something inside the cards. Asking all of them costs a third of every new row.
    func explicitAlignment(
        of guide: HorizontalAlignment, in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) -> CGFloat? { nil }
    func explicitAlignment(
        of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) -> CGFloat? { nil }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for view in subviews {
            let frame = view[Frame.self]
            view.place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY), proposal: ProposedViewSize(frame.size))
        }
    }
}
