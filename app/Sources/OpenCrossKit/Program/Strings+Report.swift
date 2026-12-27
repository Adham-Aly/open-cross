import CoreBindings

extension Strings {
    enum Report {
        static func title(_ name: String) -> String { "Report about \(Common.quoted(name))" }
        static let detail = "For whoever helps you. This is all that is copied: your user name and the name of your Mac are left out."
        /// For VoiceOver.
        static let label = "Report"
        static let copy = "Copy"
        static func failedStart(_ message: UiMessage, mac: String) -> String {
            [
                "\(Brand.name) \(Brand.version) did not start.", "macOS \(mac)", "", "\(message.title) (\(message.code))", message.body,
                message.detail,
            ].joined(separator: "\n")
        }
        static let copied = "The report is copied. Paste it into a message."
    }
}
