import CoreBindings
import SwiftUI

/// The programs beside the one that brought them, each with its own button.
struct CardWellView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.colorScheme) private var scheme
    let card: HomeCard
    let well: CardWell
    let selection: String?

    var body: some View {
        let hidden = card.others.dropFirst(well.visible)
        VStack(spacing: 0) {
            Grid(horizontalSpacing: CardWell.inset, verticalSpacing: 0) {
                let count = well.visible + (hidden.isEmpty ? 0 : 1)
                ForEach(Array(stride(from: 0, to: count, by: well.columns)), id: \.self) { start in
                    GridRow {
                        ForEach(start..<start + well.columns, id: \.self) { index in
                            if index < well.visible {
                                MemberRow(program: card.others[index], isSelected: selection == card.others[index].id)
                            } else if index < count {
                                MoreRow(card: card, hidden: Array(hidden), isSelected: selection == HomeTarget.more(of: card.id))
                            } else {
                                Color.clear.frame(height: 0)
                            }
                        }
                    }
                }
            }
            if well.isOpen { FewerRow(card: card, isSelected: selection == HomeTarget.fewer(of: card.id)) }
        }
        .padding(CardWell.inset)
        .padding(.top, well.spaceAbove(others: card.others.count))
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background {
            RoundedRectangle(cornerRadius: CardShape.corner - CardWell.inset, style: .continuous)
                .fill(scheme == .dark ? .black.opacity(0.2) : .white.opacity(0.5))
                .modifier(Pressable(target: card.target) { await model.press(card.lead) })
        }
        .padding(well.isStacked ? [.horizontal, .bottom] : [.top, .bottom, .trailing], CardWell.inset)
    }
}

private struct MemberRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.captureStyle) private var captureStyle
    @Environment(\.dropAction) private var dropAction
    @Environment(\.isSelectionEmphasised) private var isEmphasised
    @State private var isUnderPointer = false
    let program: ProgramView
    let isSelected: Bool

    var body: some View {
        let isHovered = isUnderPointer || captureStyle?.hovered == program.id
        // The day it was last opened would only be noise here.
        let hasStatus = StatusLine.isNeeded(for: program, in: model)
        HStack(spacing: 10) {
            WithIcon(source: .file(program.iconPath), size: 40) { IconPicture(icon: $0, size: 40, isGame: program.isGame) }
            VStack(alignment: .leading, spacing: 0) {
                Text(program.name).font(.body.weight(.medium)).lineLimit(hasStatus ? 2 : 3).truncationMode(.middle).help(program.name)
                if hasStatus { StatusLine(program: program).font(.callout) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            ProgramButtons(program: program, isProminent: isHovered || isSelected && isEmphasised, size: .small).focusable(isSelected)
        }
        .padding(.horizontal, 8).frame(height: CardWell.row)
        .modifier(RowBackground(isHovered: isHovered, isSelected: isSelected, isDropTarget: dropAction?.program?.id == program.id))
        .onHover { isUnderPointer = $0 }
        .modifier(Pressable(target: program.id) { await model.press(.program(program)) })
        .contextMenu { ProgramMenu(program: program) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(program.name)
        .accessibilityValue(Strings.Home.spoken(program, work: model.wordsForWork(on: program), in: program.bottleName, now: model.today).value)
        .accessibilityHint(Strings.Home.spoken(program, work: model.wordsForWork(on: program), now: model.today).hint)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { Task { await model.press(.program(program)) } }
        .accessibilityActions { ProgramActions(program: program) }
    }
}

private struct RowBackground: ViewModifier {
    @Environment(\.isSelectionEmphasised) private var isEmphasised
    let isHovered: Bool
    let isSelected: Bool
    var isDropTarget = false

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: 9, style: .continuous)
        content
            .background(.primary.opacity(isHovered || isSelected ? 0.06 : 0), in: shape)
            .overlay {
                if isSelected || isDropTarget {
                    shape.strokeBorder(
                        isEmphasised || isDropTarget
                            ? AnyShapeStyle(.tint) : AnyShapeStyle(Color(nsColor: .unemphasizedSelectedContentBackgroundColor)), lineWidth: 2)
                }
            }
            .contentShape(shape)
    }
}

/// In the last place when there are more programs than places.
private struct MoreRow: View {
    @Environment(AppModel.self) private var model
    @State private var isUnderPointer = false
    let card: HomeCard
    let hidden: [ProgramView]
    let isSelected: Bool

    var body: some View {
        Button { model.expanded.insert(card.id) } label: {
            HStack(spacing: 10) {
                HStack(spacing: -19) {
                    ForEach(Array(hidden.prefix(3).enumerated()), id: \.element.id) { index, program in
                        WithIcon(source: .file(program.iconPath), size: 26) { IconPicture(icon: $0, size: 26, isGame: program.isGame) }
                            .shadow(color: .black.opacity(0.25), radius: 2, y: 1).zIndex(-Double(index))
                    }
                }
                Text(Strings.Home.more(hidden.count)).font(.body.weight(.medium))
                Spacer()
                Image(systemName: "chevron.down").font(.callout.weight(.semibold)).foregroundStyle(.quiet)
                    // Under the middle of the buttons.
                    .frame(width: CardButtonStyle.Size.small.width)
            }
            .padding(.horizontal, 8).frame(height: CardWell.row)
            .modifier(RowBackground(isHovered: isUnderPointer, isSelected: isSelected))
        }
        .buttonStyle(.plain).focusable(isSelected)
        .onHover { isUnderPointer = $0 }
        .accessibilityLabel(Strings.Home.showMore(hidden.count, of: card))
    }
}

private struct FewerRow: View {
    @Environment(AppModel.self) private var model
    @State private var isUnderPointer = false
    let card: HomeCard
    let isSelected: Bool

    var body: some View {
        Button { model.fold(card) } label: {
            Label(Strings.Home.showFewer, systemImage: "chevron.up").font(.body.weight(.medium)).foregroundStyle(.quiet)
                .frame(maxWidth: .infinity).frame(height: CardWell.fold)
                .modifier(RowBackground(isHovered: isUnderPointer, isSelected: isSelected))
        }
        .buttonStyle(.plain).focusable(isSelected)
        .onHover { isUnderPointer = $0 }
    }
}
