import AppKit
import Sparkle

/// Why there is no update, in our words. Sparkle's own speak of signatures and of the developer.
struct UpdateAlert: Equatable {
    let title: String
    let detail: String
    let canTryAgain: Bool

    /// `isDownloading`: Sparkle has one number for a feed and for an update that could not be loaded.
    init(_ error: any Error, isDownloading: Bool = false) {
        let error = error as NSError
        let code = error.domain == SUSparkleErrorDomain ? SUError(rawValue: OSStatus(error.code)) : nil
        switch code {
        case .runningFromDiskImageError, .runningTranslocated:
            (title, detail, canTryAgain) = (Strings.Shell.moveTitle, Strings.Update.moveDetail, false)
        case .downloadError:
            (title, detail, canTryAgain) = (isDownloading ? Strings.Update.notDownloaded : Strings.Update.notLooked, Strings.Update.connection, true)
        case .appcastParseError:
            (title, detail, canTryAgain) = (Strings.Update.notLooked, Strings.Update.notOurs, true)
        case _ where Self.isRefused(error):
            (title, detail, canTryAgain) = (Strings.Update.refused, Strings.Update.notOurs, true)
        default:
            (title, detail, canTryAgain) = (Strings.Update.notInstalled, Strings.Update.nothingChanged, true)
        }
    }

    /// A download that is not what was signed. Sparkle says only that installing failed, and puts the reason inside.
    private static func isRefused(_ error: NSError) -> Bool {
        let refusals: [SUError] = [.signatureError, .validationError, .unarchivingError]
        return error.domain == SUSparkleErrorDomain && refusals.contains { Int($0.rawValue) == error.code }
            || error.underlyingErrors.contains { isRefused($0 as NSError) }
    }

    /// Over all windows, because the main one may be closed. True: try again.
    @discardableResult @MainActor func ask() -> Bool {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        alert.addButton(withTitle: canTryAgain ? Strings.title(of: .retry) : Strings.Common.ok)
        if canTryAgain { alert.addButton(withTitle: Strings.Common.cancel) }
        NSApp.activate()
        return alert.runModal() == .alertFirstButtonReturn && canTryAgain
    }
}
