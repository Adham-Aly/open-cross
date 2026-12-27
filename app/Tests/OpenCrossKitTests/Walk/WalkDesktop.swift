import CoreBindings
import Foundation

@testable import OpenCrossKit

/// The Mac around the app: panels wait for the command `choose`, and everything else is only written down.
@MainActor final class WalkDesktop: Desktop {
    /// What the open panel says, and who waits for its answer.
    private(set) var panel: String?
    private var waiting: CheckedContinuation<[String], Never>?
    /// What happened outside the window since the last time somebody looked.
    private var news: [String] = []

    let isActive = true

    /// No paths: Cancel.
    func answer(_ paths: [String]) throws {
        guard let waiting else { throw TestingError(description: "no file panel is open") }
        (panel, self.waiting) = (nil, nil)
        waiting.resume(returning: paths)
    }

    func takeNews() -> [String] {
        defer { news = [] }
        return news
    }

    private func ask(_ message: String) async -> [String] {
        panel = message
        return await withCheckedContinuation { waiting = $0 }
    }

    func choosePrograms(_ kind: AddKind?, message: String) async -> [String] { await ask(message) }
    func chooseAnything(message: String) async -> [String] { await ask(message) }
    func chooseFile(message: String) async -> String? { await ask(message).first }
    func chooseFileOrFolder(message: String) async -> String? { await ask(message).first }
    func chooseProgramFile(message: String, in folder: String?) async -> String? { await ask(message).first }
    var hasToldAboutCopies = false
    func chooseFolder(message: String) async -> String? { await ask(message).first }
    func chooseSharedFolder(message: String) async -> SharedFolder? {
        await ask(message).first.map { SharedFolder(path: $0, writable: false) }
    }

    func activate() { news.append("the app came to the front") }
    func activateOtherCopy() { news.append("the other copy of the app came to the front") }
    func quit() { news.append("the app quit") }
    func reveal(_ path: String) { news.append("Finder shows \(path)") }
    func openLog(_ path: String) { news.append("the log \(path) was opened") }
    func openSoftwareUpdate() { news.append("Software Update was opened") }
    func copy(_ text: String) { news.append("copied: \(text)") }
    func notify(title: String, body: String) { news.append("notification: \(title). \(body)") }
    func announce(_ text: String) { news.append("VoiceOver says: \(text)") }
    func forgetPreferences() async { news.append("the app's preferences were deleted") }
}
