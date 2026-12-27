import CoreBindings
import SwiftUI

/// A card of the home screen: a job or a program, and beside it whatever was installed with it. One view for all of them, so that a
/// job turns into its program in place.
struct CardView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reducesMotion
    @Environment(\.captureStyle) private var captureStyle
    @Environment(\.dropAction) private var dropAction
    @Environment(\.isSelectionEmphasised) private var isEmphasised
    @State private var isUnderPointer = false
    /// Over the well the buttons of its rows light up, not that of the card.
    @State private var isFaceUnderPointer = false

    let card: HomeCard
    let well: CardWell?
    /// Of a single card.
    let width: CGFloat
    /// The selection if it is this card or something in it.
    let selection: String?

    private var isSelected: Bool { selection == card.target }
    private var isShownHovered: Bool { captureStyle?.hovered == card.target }

    var body: some View {
        let isRaised = isUnderPointer || isShownHovered
        WithIcon(source: source, size: CardShape.icon) { icon in
            let isStacked = well?.isStacked ?? false
            let layout = isStacked ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(alignment: .top, spacing: 0))
            layout {
                face(icon).frame(width: width, height: CardShape.height)
                if let well { CardWellView(card: card, well: well, selection: selection) }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background {
                CardSurface(palette: icon?.palette ?? .neutral, light: CGPoint(x: width / 2, y: 72), isRaised: isRaised)
            }
        }
        .overlay { SelectionRing(isSelected: isSelected, isDropTarget: isDropTarget) }
        .offset(y: isRaised && !reducesMotion ? -2 : 0)
        .animation(.easeOut(duration: 0.16), value: isRaised)
        .contentShape(.rect(cornerRadius: CardShape.corner))
        .onHover { isUnderPointer = $0 }
        .contextMenu { menu }
    }

    private var isDropTarget: Bool { dropAction?.program?.id == card.target }

    private var source: ProgramIcon.Source {
        switch card.lead {
        case .job(let job): model.icon(of: job)
        case .program(let program): .file(program.iconPath)
        }
    }

    // MARK: The card itself, without the well

    private func face(_ icon: Icon?) -> some View {
        let isHovered = isFaceUnderPointer || isShownHovered
        let isActive = isHovered || isSelected && isEmphasised
        return CardFace(icon: icon, isGame: isGame, name: name, isDimmed: isDimmed) {
            switch card.lead {
            case .job(let job):
                let status = model.status(of: job)
                StatusWords(Strings.Add.words(for: status, of: job), sign: status.needsAttention ? .warning : nil)
                    .modifier(StatusText())
            case .program(let program): StatusLine(program: program, idle: Strings.Home.count(of: card))
            }
        } buttons: {
            Group {
                switch card.lead {
                case .job(let job): JobButtons(job: job, isProminent: isActive)
                case .program(let program): ProgramButtons(program: program, isProminent: isActive)
                }
            }
            // With full keyboard access, Tab goes on from the cards to the buttons of the selected one.
            .focusable(isSelected)
        }
        .overlay(alignment: .topTrailing) { if isHovered || isSelected { more.padding(10).transition(.opacity) } }
        .animation(.easeOut(duration: 0.16), value: isActive)
        .contentShape(.rect)
        .onHover { isFaceUnderPointer = $0 }
        .modifier(Pressable(target: card.target) { await model.press(card.lead) })
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken.label)
        .accessibilityValue(spoken.value)
        .accessibilityHint(spoken.hint)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { Task { await model.press(card.lead) } }
        .accessibilityActions { actions }
    }

    private var more: some View {
        Menu {
            menu
        } label: {
            Label(Strings.Home.more, systemImage: "ellipsis")
        }
        .menuStyle(.button).buttonStyle(RoundButtonStyle(size: 26)).menuIndicator(.hidden).fixedSize().help(Strings.Home.more)
    }

    @ViewBuilder private var menu: some View {
        switch card.lead {
        case .job(let job): JobMenu(job: job)
        case .program(let program): ProgramMenu(program: program)
        }
    }

    private var name: String {
        switch card.lead {
        case .job(let job): job.title
        case .program(let program): program.name
        }
    }

    private var isGame: Bool { if case .program(let program) = card.lead { program.isGame } else { false } }

    private var isDimmed: Bool {
        if case .job(let job) = card.lead { job.phase.isActive && !job.needsAnswer } else { false }
    }

    // MARK: VoiceOver

    private var spoken: Strings.Home.Spoken {
        switch card.lead {
        case .job(let job): Strings.Home.spoken(job, model.status(of: job))
        case .program(let program):
            Strings.Home.spoken(program, work: model.wordsForWork(on: program), count: Strings.Home.count(of: card), now: model.today)
        }
    }

    @ViewBuilder private var actions: some View {
        switch card.lead {
        case .job(let job): JobMenu(job: job)
        case .program(let program): ProgramActions(program: program)
        }
        if let well, well.visible < card.others.count {
            Button(Strings.Home.showAll(of: card)) { model.expanded.insert(card.id) }
        }
        if let well, well.isOpen { Button(Strings.Home.showFewer) { model.fold(card) } }
    }
}

/// Icon in the light, name and status at the bottom left, the button at the bottom right.
private struct CardFace<Status: View, Buttons: View>: View {
    let icon: Icon?
    let isGame: Bool
    let name: String
    let isDimmed: Bool
    @ViewBuilder let status: Status
    @ViewBuilder let buttons: Buttons

    var body: some View {
        VStack(spacing: 0) {
            IconPicture(icon: icon, size: CardShape.icon, isGame: isGame)
                // One picture, so that it has one shadow.
                .compositingGroup()
                .saturation(isDimmed ? 0.2 : 1).opacity(isDimmed ? 0.55 : 1)
                .shadow(color: .black.opacity(isDimmed ? 0 : 0.22), radius: 9, y: 5)
                .animation(.easeInOut(duration: 0.35), value: isDimmed)
                .frame(maxHeight: .infinity).padding(.top, 10)
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .bottom, spacing: 0) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(name).font(.title3.weight(.semibold)).lineLimit(1).fixedSize()
                        // Without this the space beside it would take half of what it needs.
                        status.font(.callout).fixedSize()
                    }
                    Spacer(minLength: 10)
                    buttons
                }
                // A long name takes the whole width, and the button moves below it.
                VStack(alignment: .leading, spacing: 5) {
                    Text(name).font(.title3.weight(.semibold)).lineLimit(2).help(name)
                    HStack(spacing: 10) {
                        status.font(.callout).layoutPriority(1)
                        Spacer(minLength: 0)
                        buttons
                    }
                }
            }
            .padding([.horizontal, .bottom], 14)
        }
    }
}

/// Around whatever is selected, or would take the dropped file.
struct SelectionRing: View {
    @Environment(\.isSelectionEmphasised) private var isEmphasised
    let isSelected: Bool
    var isDropTarget = false

    var body: some View {
        if isSelected || isDropTarget {
            RoundedRectangle(cornerRadius: CardShape.corner + 4, style: .continuous)
                .strokeBorder(
                    isEmphasised || isDropTarget ? AnyShapeStyle(.tint) : AnyShapeStyle(Color(nsColor: .unemphasizedSelectedContentBackgroundColor)),
                    lineWidth: 3)
                .padding(-4)
                .allowsHitTesting(false)
        }
    }
}

/// A click selects, a double click does what the button does.
struct Pressable: ViewModifier {
    @Environment(AppModel.self) private var model
    let target: String
    let press: @MainActor () async -> Void
    @State private var details: Task<Void, Never>?

    func body(content: Content) -> some View {
        // One gesture, which the buttons on the card come before: a click on Play is none on the card.
        content.gesture(TapGesture(count: 2).onEnded(doubleClick).simultaneously(with: TapGesture().onEnded(click)))
    }

    /// The first click selects, the next one opens the details. It may be half of a double click, and then nothing may move.
    private func click() {
        let wasSelected = model.selection == target
        model.selection = target
        details?.cancel()
        details = Task {
            guard (try? await Task.sleep(for: .seconds(NSEvent.doubleClickInterval))) != nil, wasSelected, model.selection == target else { return }
            model.showsDetails = true
        }
    }

    private func doubleClick() {
        details?.cancel()
        Task { await press() }
    }
}

/// What VoiceOver offers for a program besides its button.
struct ProgramActions: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView

    var body: some View {
        if model.canRun(.stop, on: program) {
            Button(Strings.LibraryPage.title(of: .stop, on: program)) { Task { await model.run(.stop, on: program) } }
        }
        Button(Strings.Common.showDetails) { model.showDetails(of: program.id) }
    }
}

extension EnvironmentValues {
    /// The selection is grey while something else has the keyboard or the window is not in front, as in Finder.
    @Entry var isSelectionEmphasised = false
}
