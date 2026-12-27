import CoreBindings
import SwiftUI

extension View {
    /// The alert for a failed call. A window with an open sheet cannot show one, so the sheet does it then.
    func failureAlert(isPresenting: Bool, settings: Bool = false) -> some View {
        modifier(FailureAlert(isPresenting: isPresenting, settings: settings))
    }
}

private struct FailureAlert: ViewModifier {
    @Environment(AppModel.self) private var model
    let isPresenting: Bool
    /// The Settings window shows its own failures, the main window all others, and those as well once Settings is closed.
    let settings: Bool

    private var failure: Failure? {
        guard isPresenting, let failure = model.failure, (failure.subject == .settings && model.isSettingsOpen) == settings else { return nil }
        return failure
    }

    func body(content: Content) -> some View {
        content.alert(
            failure?.message.title ?? "",
            isPresented: Binding(get: { failure != nil }, set: { if !$0, failure != nil { model.failure = nil } }),
            presenting: failure
        ) { failure in
            let buttons = model.buttons(for: failure)
            if buttons.count == 1 {
                // It only confirms that the message was read. As a cancel button it would not take Return.
                Button(Strings.Common.ok) { Task { await model.answer(failure, with: buttons[0].action) } }
            } else {
                ForEach(buttons) { button in
                    Button(button.title, role: button.role) { Task { await model.answer(failure, with: button.action) } }
                }
            }
        } message: { failure in
            Text(failure.message.body)
        }
    }
}
