import SwiftUI

/// Always the last card. All of it opens the file panel; Steam has a link of its own until it is there.
struct AddCard: View {
    @Environment(AppModel.self) private var model
    @Environment(\.colorSchemeContrast) private var contrast
    @State private var isUnderPointer = false
    let isSelected: Bool

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: CardShape.corner, style: .continuous)
        let offersSteam = model.steam == nil
        Button { Task { await model.press(HomeTarget.add) } } label: {
            VStack(spacing: 3) {
                Image(systemName: "plus").font(.system(size: 24, weight: .medium)).foregroundStyle(.tint)
                    .frame(width: 52, height: 52).background(.tint.opacity(isUnderPointer ? 0.2 : 0.12), in: .circle).padding(.bottom, 8)
                Text(Strings.Home.addTitle).font(.title3.weight(.semibold))
                Text(Strings.Home.addDetail).font(.callout).foregroundStyle(.quiet)
            }
            .padding(.bottom, offersSteam ? 26 : 0)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(.primary.opacity(isUnderPointer ? 0.05 : 0.02), in: shape)
            .overlay { shape.strokeBorder(.primary.opacity(contrast == .increased ? 1 : 0.22), style: StrokeStyle(lineWidth: 1.5, dash: [7, 6])) }
            .contentShape(shape)
        }
        .buttonStyle(.plain).focusable(isSelected)
        .accessibilityLabel(Strings.Home.addTitle)
        .accessibilityHint(Strings.Home.addHint)
        .overlay(alignment: .bottom) {
            if offersSteam {
                AsyncButton(Strings.Common.addSteam) { await model.addSteam() }
                    .buttonStyle(.link).font(.callout.weight(.medium)).padding(.bottom, 16)
            }
        }
        .overlay(alignment: .topTrailing) {
            Button { model.showWhatToAdd() } label: { Label(Strings.Panel.help, systemImage: "questionmark") }
                .buttonStyle(RoundButtonStyle(size: 26)).help(Strings.Panel.help).padding(10)
        }
        .overlay { SelectionRing(isSelected: isSelected) }
        .animation(.easeOut(duration: 0.16), value: isUnderPointer)
        .onHover { isUnderPointer = $0 }
    }
}
