import CoreBindings
import Foundation

extension Strings {
    /// Copies of a program's saves that the app makes itself: before an update, and before others are brought back.
    enum EarlierSaves {
        private static func update(_ kind: EarlierKind) -> String? {
            switch kind {
            case .beforeMacosUpdate: "macOS"
            case .beforeAppUpdate: Brand.name
            case .beforeBringingBack: nil
            }
        }
        /// When there is only one, and an update was the reason for it.
        private static func update(_ copies: [CoreBindings.EarlierSaves]) -> String? { copies.count == 1 ? update(copies[0].kind) : nil }

        /// The whole action, for menus and VoiceOver.
        static func command(_ copies: [CoreBindings.EarlierSaves]) -> String {
            update(copies).map { "Bring Back Saves from Before the \($0) Update…" } ?? "Bring Back Earlier Saves…"
        }
        // In the details the same in two parts, because there is room for a short button only.
        static func row(_ copies: [CoreBindings.EarlierSaves]) -> String { update(copies).map { "Saves from before the \($0) update" } ?? "Earlier saves" }
        static func rowDetail(_ copies: [CoreBindings.EarlierSaves], now: Date) -> String {
            let first = copies.count == 1 ? Format.day(copies[0].from, now: now) : "\(copies.count) copies"
            return "\(first) · \(Format.bytes(copies.reduce(0) { $0 + $1.bytes }))"
        }
        static let bringBack = "Bring Back…"

        /// `shared`: several programs on its card.
        static func areLarge(_ count: Int, of program: ProgramView, shared: Bool) -> String {
            let copies = count == 1 ? "This copy is large. It is deleted by itself after 30 days" : "The copies are large. They are deleted by themselves after 30 days"
            let who = program.isSteam ? "Steam" : shared ? "every program on this card" : "the program"
            return "\(copies), once \(who) has opened three times without trouble."
        }

        static func title(_ name: String, _ copies: [CoreBindings.EarlierSaves]) -> String {
            if copies.count > 1 { return "Which saves of \(Common.quoted(name)) do you want back?" }
            return "Bring back \(update(copies).map { "the saves of \(Common.quoted(name)) from before the \($0) update" } ?? "the earlier saves of \(Common.quoted(name))")?"
        }
        static func reason(_ copy: CoreBindings.EarlierSaves) -> String {
            let reason = update(copy.kind).map { "Before the \($0) update" } ?? "Before you brought others back"
            return "\(reason) · \(Format.bytes(copy.bytes))"
        }
        static func what(at time: String) -> String {
            "Its saves and settings go back to how they were on \(time). What was saved after that is not in them."
        }
        static let presentStay = "The present ones are kept as a copy, so you can change your mind. "
            + "Its documents stay as they are, except for saved games and settings among them."
        static func alsoOf(_ names: [String]) -> String { "The same happens to what shares its saves: \(Common.list(names, upTo: 4))." }
        static let aboutSteam = "This is about Steam and all its games. The games themselves are not touched."
        static let notOfSteam = "Saves that Steam keeps for its cloud, or that a game keeps in its own folder, are not in the copy and stay as they are."
        /// Files of another version, that came with the program, must not come back into this one.
        static let updatedSince = "It was updated since then, so files in its own folder go back only if their names say that they are saves or settings."
        static let accept = "Bring Back"

        static let working = "Bringing back the saves…"
        static func done(_ name: String, _ copy: CoreBindings.EarlierSaves, at time: String) -> String {
            let which = update(copy.kind).map { "from before the \($0) update" } ?? "from \(time)"
            return "The saves of \(name) \(which) are back. The ones you had are in its details, if you want them again."
        }
        static let notDone = "The saves were not brought back"
        /// The title of a full disk says what the body only gives amounts for, if it knows any.
        static func notDoneDetail(_ why: UiMessage) -> String {
            let title = why.body.isEmpty || why.code == "disk-full" ? "\(why.title)." : ""
            return [title, why.body, "Nothing was changed."].filter { !$0.isEmpty }.joined(separator: " ")
        }
    }
}
