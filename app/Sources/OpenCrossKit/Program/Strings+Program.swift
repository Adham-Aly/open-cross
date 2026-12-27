import CoreBindings

extension Strings {
    enum Program {
        // Try a Fix
        static func title(of fix: String) -> String { "Try this fix: \(fix)" }
        /// What did not help was taken back, so these are the ones in use.
        static func applied(_ fixes: [String]) -> String { "Changed so far: \(Common.list(fixes))" }
        static let undoAll = "Undo All"
        static let undone = "The original settings are back."
        static let apply = "Apply"
        static let applying = "Applying…"
        static func progress(_ job: JobView) -> String {
            job.detail.isEmpty ? Strings.Add.phase(job.phase) : "\(Strings.Add.phase(job.phase)) \(job.detail)"
        }
        static let goesOn = "You can close this. The download goes on."
        static let applied = "Fix applied"
        /// The menu item and button, without its dots.
        static let tryAFix = "Try a Fix"
        static let tryItNow = "Try the program now. If it still does not work, choose \(tryAFix) again."
        static let restartToTry = "Restart the program to try it. If it still does not work, choose \(tryAFix) again."
        static let noneLeft = "This program does not work here yet"
        /// A fix that the app found by itself stays: without it the program would not start.
        static func noneLeftDetail(isUndone: Bool) -> String {
            isUndone
                ? "There is no other fix to try, and your settings are back as they were. A report helps whoever looks into it."
                : "If it does not work, a report helps whoever looks into it."
        }
        /// There is no fix, but there are other things to do.
        static let noFixLeft = "There is no other fix"
        static func otherWays(isUndone: Bool) -> String {
            "\(isUndone ? "Your settings are back as they were. " : "")Something else may help:"
        }

        /// Before anything that stops a program by itself.
        static func closedFirst(_ open: [String]) -> String {
            let names = Common.list(open.map(Common.quoted))
            return open.count == 1
                ? "\(names) is open and will be closed first. Unsaved work in it will be lost."
                : "\(names) are open and will be closed first. Unsaved work in them will be lost."
        }

        // One that hung when it was opened
        static func reopening(_ name: String) -> String { "\(name) stopped responding" }
        static let reopeningDetail = "\(Brand.name) closed it and is opening it again. This can take a few minutes."

        // One that stays with the engine from before an update
        static let moving = "Trying the newer part…"
        static let movingDetail = "This usually takes some seconds, and sometimes a few minutes. You can use your other programs."
        static func moved(_ name: String) -> String { "\(name) now uses the newer part that runs Windows programs." }

        // Undo
        static func undoTitle(_ name: String) -> String { "Undo the last install of \(Common.quoted(name))?" }
        static func undoDetail(_ name: String) -> String {
            "\(Common.quoted(name)) goes back to how it was before that install. Your saves and settings stay as they are."
        }
        static let undo = "Undo"

        // Added files
        static func removeAddedTitle(_ name: String) -> String { "Remove added files from \(Common.quoted(name))?" }
        static let removeAddedDetail = "Files they replaced come back. Your saves and settings stay as they are."
        /// "Textures" with "120 files · Dec 25"
        static func added(files: UInt32, on day: String) -> String { files > 1 ? "\(files) files · \(day)" : day }

        // What came with it
        static func setupFilesTitle(_ name: String) -> String { "Run what came with \(Common.quoted(name))?" }
        static func setupFilesDetail(knows: Bool) -> String {
            "Many games bring files that have to run once before they start. "
                + (knows ? "The ticked ones are the likely ones." : "Tick what the game’s instructions name, or try one after another.")
        }
        static let setupFilesBack = "They run one after another, then the program opens. If it does not help, you can undo it."
        static func runSetupFiles(_ count: Int) -> String { count < 2 ? "Run and Try Again" : "Run \(count) and Try Again" }
        static let wasRun = "Done"

        // Rename
        static func renameTitle(_ name: String) -> String { "Rename \(Common.quoted(name))" }
        static let name = "Name"
        static let rename = "Rename"
        static let nameMissing = "Type a name."
        static func nameTooLong(_ limit: Int) -> String { "A name can have up to \(limit) characters." }
        static let nameHasControlCharacters = "A name has to be one line of text."

        // Run a command
        static let commandTitle = "Run a Command"
        static let command = "Command"
        static let commandExample = "cmd /c dir"
        static func commandDetail(_ name: String) -> String { "Runs inside \(Common.quoted(name))" }
        static let output = "Output"
        static let outputLater = "The output appears here when the command ends."
        static let running = "Running…"
        static let noOutput = "The command ended without output."
        static let commandEnded = "The command ended."
        static let run = "Run"

        // Advanced
        static let advancedTitle = "Advanced"
        static let graphics = "Graphics"
        static let graphicsEngine = "Graphics engine"
        static let graphicsChoices = [("automatic", "Automatic"), ("compatible", "Compatible"), ("alternative", "Alternative (Mullion)")]
        /// Not every engine has the last one.
        static func graphicsChoices(for program: ProgramView) -> [(String, String)] {
            graphicsChoices.filter { program.hasAlternativeGraphics || $0.0 != "alternative" }
        }
        /// What Automatic uses now, when that is not what it starts with.
        static func automatic(using set: GraphicsSet) -> String {
            switch set {
            case .usual: graphicsChoices[0].1
            case .compatible: "\(graphicsChoices[0].1) (using \(graphicsChoices[1].1))"
            case .alternative: "\(graphicsChoices[0].1) (using Alternative)"
            }
        }
        /// Why. Nil when there is nothing to tell.
        static func reason(for graphics: GraphicsInUse) -> String? {
            let name = switch graphics.set {
            case .usual: String?.none
            case .compatible: graphicsChoices[1].1
            case .alternative: "Alternative"
            }
            guard let name else { return nil }
            switch graphics.chosenBy {
            case .afterFailedStart: return "Automatic uses \(name) now, because this program did not start with the usual one."
            case .automatic: return "Automatic uses \(name) now, because this program needs it."
            case .tryAFix, .person: return nil
            }
        }
        static let hideDirect3D12 = "Use Direct3D 11 instead of 12"
        static let appleOpenGL = "Use Apple’s OpenGL"
        static let overlay = "Show performance overlay"
        static let behavior = "Behavior"
        static let language = "Language"
        static let sameAsMac = "Same as Mac"
        static let arithmetic = "Calculations"
        static let arithmeticChoices = [("automatic", "Automatic"), ("exact", "Exact"), ("fast", "Fast")]
        static let olderPrograms = "Older-program mode"
        static let fastSync = "Fast synchronization"
        static let fastSyncDetail = "Turn off only if the program freezes."
        static let sharedSettings = "Language and fast synchronization also apply to the programs installed together with this one."
        static let startOptions = "Start options"
        static let arguments = "Arguments"
        static let argumentsExample = "None"
        static let argumentsOneLine = "The arguments have to be one line of text."
        static let environment = "Environment"
        static let environmentDetail = "Variables set for this program only."
        static let value = "Value"
        static func value(of variable: String) -> String { variable.isEmpty ? value : "\(value) of \(variable)" }
        static let addVariable = "Add Variable"
        static func removeVariable(_ name: String) -> String { name.isEmpty ? "Remove Variable" : "Remove \(name)" }
        static let variableNeedsName = "This variable needs a name."
        static let variableHasEquals = "A name cannot contain “=”."
        static let variableOneLine = "Name and value have to be one line of text."
        static func variableTwice(_ name: String) -> String { "\(Common.quoted(name)) is there twice." }
        static let cannotSave = "Some start options cannot be used."
        static let windowsTools = "Windows tools"
        static let files = "Files"
        static let openCDrive = "Open C: Drive"
        static let duplicate = "Duplicate"
        static let duplicated = "Duplicated"
        static func restartTitle(_ name: String) -> String { "Restart the Windows of \(Common.quoted(name))?" }
        static let runCommand = "Run a Command…"
        static let nextTime = "Changes apply the next time the program opens."
        static let restoreDefaults = "Restore Defaults"

        static func title(of tool: WindowsTool) -> String {
            switch tool {
            case .settings: "Windows Settings"
            case .taskManager: "Task Manager"
            case .controllers: "Controllers"
            case .registry: "Registry"
            case .restart: "Restart This Program’s Windows"
            }
        }
    }
}
