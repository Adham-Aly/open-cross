import SwiftUI

/// How far something is, or only that it goes on.
struct ProgressBar: View {
    let fraction: Double?
    let label: String

    var body: some View {
        Group {
            // Two views on purpose: a bar of macOS that has once shown only that it goes on stays empty when it gets values.
            if let fraction { ProgressView(value: fraction) } else { ProgressView() }
        }
        .progressViewStyle(.linear)
        .accessibilityLabel(label)
    }
}
