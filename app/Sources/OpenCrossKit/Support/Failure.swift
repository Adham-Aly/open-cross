import CoreBindings
import Foundation
import SwiftUI

/// What a message is about. It decides what its buttons do.
enum Subject: Equatable, Sendable {
    case app
    case engine
    case settings
    case job(JobView.ID)
    case program(ProgramView.ID)

    var isProgram: Bool { if case .program = self { true } else { false } }

    /// Of the job or program.
    var id: String? {
        switch self {
        case .job(let id), .program(let id): id
        case .app, .engine, .settings: nil
        }
    }
}

/// A call that failed, a job that ended with a remark or a program that has to restart: an alert waits for the answer.
struct Failure: Identifiable {
    let id = UUID()
    let message: UiMessage
    let subject: Subject
    /// Makes the same call again. Nil when there was none.
    let again: (@MainActor () async -> Void)?
    /// Where the usual words on a button do not fit.
    var titles: [UiAction: String] = [:]
}

/// One button of a message, already filtered: it only exists when it can do something.
struct MessageButton: Identifiable, Equatable {
    let action: UiAction
    let title: String
    var id: UiAction { action }

    init(_ action: UiAction, about subject: Subject, title: String? = nil) {
        self.action = action
        self.title =
            switch (action, subject) {
            // A failed job goes at once; there is nothing left to ask about.
            case (.removeProgram, .job): Strings.Common.remove
            default: title ?? Strings.title(of: action)
            }
    }

    var role: ButtonRole? {
        switch action {
        // Return must not press what loses work.
        case .removeProgram, .stopAndContinue, .stop: .destructive
        case .dismiss: .cancel
        default: nil
        }
    }
}
