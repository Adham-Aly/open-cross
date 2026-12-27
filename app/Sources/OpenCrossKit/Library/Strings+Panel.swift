import Foundation

extension Strings {
    /// What can be added, and the set-up below it.
    enum Panel {
        static let title = "Run Windows games and apps on your Mac"
        static let drop = "Drop a game or app here"
        static let folder = "Its whole folder"
        static let folderDetail = "This works best"
        static let archive = "An archive"
        static let archiveDetail = ".zip, .7z or .rar"
        static let installer = "An installer or executable"
        static let installerDetail = ".exe or .msi"
        static let choose = "Choose…"
        /// For VoiceOver, which reads the three buttons without the pictures above them.
        static func chooseLabel(_ kind: AddKind) -> String {
            switch kind {
            case .folder: "Choose a folder"
            case .archive: "Choose an archive"
            case .installer: "Choose an installer or executable"
            }
        }
        static func menuItem(_ kind: AddKind) -> String {
            switch kind {
            case .folder: "Folder…"
            case .archive: "Archive…"
            case .installer: "Installer or Executable…"
            }
        }
        static let stays = "Your files stay on this Mac."
        static let wholeFolderDetail = "A program needs the files beside it, so an .exe taken out of its folder does not start."
        static let askDetail = "For a folder or an archive you are asked once which program to run."
        static let copyDetail = "What you add is copied into \(Brand.name). You can delete the original."
        static let help = "What You Can Add"

        static let steamTitle = "Games on Steam?"
        static let steamDetail = "Sign in to Steam and your games appear here."

        static func setupTitle(hasDownload: Bool) -> String { hasDownload ? "First, the part that runs Windows programs" : "Ready to set up" }
        static func setupDetail(download: UInt64, disk: UInt64) -> String {
            download == 0
                ? "Everything needed is already on this Mac. It takes about \(Format.bytes(disk)) on your disk."
                : "One download of \(Format.bytes(download)), only this once. It takes about \(Format.bytes(disk)) on your disk."
        }
        static let alreadyDrop = "You can already drop something. It is added right after."
        /// Nil when nothing waits.
        static func comingNext(_ files: [String]) -> String? {
            switch files.count {
            case 0: nil
            case 1: "\(Common.quoted(files[0])) is added as soon as this is done."
            default: "\(files.count) items are added as soon as this is done."
            }
        }
    }
}
