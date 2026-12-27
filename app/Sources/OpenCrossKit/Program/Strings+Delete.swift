import CoreBindings

extension Strings {
    /// Before a program is deleted, and the copy of its saves.
    enum Delete {
        static func title(_ name: String) -> String { "Delete \(Common.quoted(name))?" }
        static let forGood = "This cannot be undone."
        static let measuring = "Looking at what there is…"
        static func deleting(_ name: String) -> String { "Deleting \(Common.quoted(name))…" }
        static let canTakeAMinute = "This can take a minute."
        static func deleted(_ name: String) -> String { "\(name) was deleted" }

        static let lookAgain = "Look Again"

        /// Names what cannot be had back, once it is known. A folder that could not be read may hold saves too.
        static func button(_ program: ProgramView, _ offer: RemoveOffer?) -> String {
            let its: String? =
                switch offer?.games?.names.count ?? 0 {
                case 1: "Its Game"
                case 2...: "Its \(offer?.games?.names.count ?? 0) Games"
                default:
                    if let offer {
                        offer.savesBytes > 0 || !offer.unread.isEmpty ? "Its Saves" : offer.documents.map(\.count) ?? 0 > 0 ? "Its Documents" : nil
                    } else {
                        program.isSteam ? "Its Games" : nil
                    }
                }
            return "Delete \(Format.shortened(program.name, to: 28))" + (its.map { " and \($0)" } ?? "")
        }

        static func saves(_ program: ProgramView) -> String {
            program.isGame || program.isSteam ? "Saved games and settings" : "Saved data and settings"
        }
        static let noSaves = "None found"
        /// What a copy does not take. Caches and the like are not named: only what a person could miss.
        static func leftOut(_ what: LeftOutOffer) -> String {
            "The copy will not have \(files(what)), which \(what.count == 1 ? "looks" : "look") like \(parts(what))."
        }
        static func onlyLeftOut(_ what: LeftOutOffer) -> String {
            "\(noSaves). \(files(what)) \(what.count == 1 ? "looks" : "look") like \(parts(what))."
        }
        private static func parts(_ what: LeftOutOffer) -> String { what.count == 1 ? "a part of a program" : "parts of a program" }
        private static func files(_ what: LeftOutOffer) -> String {
            "\(what.count == 1 ? "1 file" : "\(what.count) files") in \(shortList(what.names))"
        }
        private static func shortList(_ names: [String]) -> String { Common.list(names, upTo: 3) }
        static func unread(_ count: Int) -> String {
            count == 1
                ? "This folder could not be opened, so there may be more than is listed here:"
                : "These folders could not be opened, so there may be more than is listed here:"
        }
        static let away = "Its disk is not connected, so this folder stays."
        /// Folders are among them, and there can be hundreds in a folder that also holds other things.
        static func inItStays(_ names: [String]) -> String {
            guard names.count <= 3 else { return "\(names.count) other items in this folder stay." }
            return "\(shortList(names.map(Common.quoted))) in it \(names.count == 1 ? "stays" : "stay")."
        }
        static let nothingInItGoes = "Nothing of yours in this folder is deleted."
        static func documents(_ count: UInt64) -> String { count == 1 ? "1 document" : "\(count) documents" }
        static func documentsDetail(_ count: UInt64) -> String { "\(count == 1 ? "It is" : "They are") included when you save a copy." }
        static let showDocuments = "Show Documents"
        static func games(_ count: Int) -> String { count == 0 ? "The games folder" : count == 1 ? "1 game" : "\(count) games" }
        static let gamesHaveSaves = "With the saves that Steam keeps there. Some may not be in its cloud."
        /// Of Steam only: what the copy cannot have.
        static let copyLacks = "A copy does not have the saves that Steam keeps with the games."
        static func program(_ program: ProgramView) -> String {
            program.isSteam ? "Steam itself" : program.isGame ? "The game" : "The program"
        }
        static func alsoGoes(_ names: [String]) -> String { "And what was installed with it: \(names.joined(separator: ", "))" }
        static let total = "Total"

        static func stays(_ program: ProgramView) -> String {
            if program.isSteam { return "Your Steam account is not affected. You can install your games again. To delete one game only, uninstall it in Steam." }
            let download = "If you still have the download, it stays."
            return program.folders.isEmpty ? download : download + " So do the folders you share with it."
        }

        // A copy of the saves
        static let saveCopy = "Save a Copy of My Saves…"
        static func chooseFolder(_ name: String) -> String { "Choose where to put a copy of the saves of \(name)." }
        static let saveHere = "Save Here"
        static func copied(_ folder: String) -> String { "Copied to \(Common.quoted(folder))" }
        static let copiedDetail = "To use them again, add the program and drop this folder on it."
        static func backTitle(_ name: String) -> String { "Bring back the saves of \(Common.quoted(name))?" }
        static func backDetail(_ copy: SavesCopy, on day: String) -> String {
            "From \(Common.quoted(Format.fileName(copy.path))), \(Format.bytes(copy.bytes)), \(day)."
        }
        static let backReplaces = "They take the place of the saves it has now. Those are kept in a folder named “Set Aside”."
        static func backFromAnother(_ name: String) -> String { "These saves come from \(Common.quoted(name))." }
        static let bringBack = "Bring Back"
        static func back(_ name: String, setAside: Bool) -> String {
            "The saves of \(name) are back." + (setAside ? " The ones before are in “Set Aside”." : "")
        }
        static func addFirst(_ name: String) -> String { "Add \(Common.quoted(name)) first" }
        static let addFirstDetail = "This folder holds a copy of its saves. Add the program, then drop this folder on it."
    }
}
