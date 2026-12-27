extension Strings {
    /// The texts behind the round help buttons. A control is named by the words it has itself, so that both change together.
    enum Help {
        static func title(of topic: HelpTopic) -> String {
            switch topic {
            case .wholeFolder: "Why the whole folder?"
            case .missingFile: "Where do I get it?"
            case .graphics, .graphicsOfOlderEngine: "Which one is right?"
            case .fix: "What does a fix do?"
            case .undo: "What goes back?"
            case .delete: "How do I keep my saves?"
            case .steamGames: "Where are Steam’s games?"
            case .setupFiles: "Which ones do I need?"
            case .window: "How do I quit or use full screen?"
            }
        }

        static func text(of topic: HelpTopic) -> String {
            switch topic {
            case .wholeFolder:
                Panel.wholeFolderDetail + " Add the folder it was in, or the archive or installer it came with."
            case .missingFile:
                "Best is the whole game again: drop its folder or archive here. A single file should come from the game’s maker or your own "
                    + "Windows PC. Files from “DLL download” sites can be harmful."
            case .graphics:
                "\(text(of: .graphicsOfOlderEngine)) Try \(alternative) for newer games that still do not work."
            case .graphicsOfOlderEngine:
                "\(automatic) starts with the best one and tries another when a program does not start. Try \(compatible) when the picture "
                    + "is black or wrong; it is slower."
            case .fix:
                "It changes one setting. Open the program and see whether it helps; if not, choose \(Program.tryAFix) again for the next one. "
                    + "Your files are not touched, and \(Program.undoAll) brings the old settings back."
            case .undo:
                "The program returns to how it was before the last installation or update. Saved games and settings stay. You can install "
                    + "it again."
            case .delete:
                "Choose \(Delete.saveCopy) first. When you add the program again, drop that folder on it, and the saves are back."
            case .steamGames:
                "In the folder that \(Brand.name)’s Settings show. Deleting Steam deletes them too; to delete one, choose "
                    + "\(LibraryPage.title(of: .delete)) on that game. To put them elsewhere, move them in Finder, then choose \(Shell.change) in Settings."
            case .setupFiles:
                "Keep the ticks as they are the first time. If the program still does not start, come back and tick more. What has run already "
                    + "says \(Program.wasRun)."
            case .window:
                "Quit in the program’s own menu, with the red button, or with \(Common.stop) on its card here. Yellow puts the window away and green "
                    + "makes it full screen. If the green button is gray, press Command-Return, which many games know. Some old games always fill the "
                    + "screen: leave them in their menu or with Command-F4 (on a laptop with fn)."
            }
        }

        /// The controls a text names, for the test that they are where it is shown.
        static func controls(in topic: HelpTopic) -> [String] {
            switch topic {
            case .graphics: [automatic, compatible, alternative]
            case .graphicsOfOlderEngine: [automatic, compatible]
            case .fix: [Program.undoAll]
            case .steamGames: [Shell.change]
            case .setupFiles: [Program.wasRun]
            case .delete: [Delete.saveCopy]
            case .window: [Common.stop]
            case .wholeFolder, .missingFile, .undo: []
            }
        }

        private static let automatic = Program.graphicsChoices[0].1
        private static let compatible = Program.graphicsChoices[1].1
        private static let alternative = "Alternative"
    }
}
