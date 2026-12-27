import CoreBindings
import Foundation

extension Strings {
    enum Add {
        static let checking = "Checking…"
        static let install = "Install"
        static let tryAnyway = "Try Anyway"
        static let installAs = "Install as:"
        static let newProgram = "A New Program"
        static func update(_ name: String) -> String { "An Update of \(name)" }
        static let showInstaller = "Show the installer’s windows"
        static func footnote(for offer: Offer) -> String {
            let trust = "Only open programs you trust."
            return offer.action == .open ? trust : "\(trust) Installing accepts the publisher’s terms."
        }

        static func title(for offer: Offer) -> String {
            switch offer.action {
            case .install: "Install \(Common.quoted(offer.title))?"
            case .open: "Open \(Common.quoted(offer.title))?"
            case .addSteam: "Add Steam?"
            }
        }

        static func detail(for offer: Offer) -> String {
            // Only Try Anyway copies a game that needs Steam.
            if offer.steam == nil, let folder = offer.copiesFolder { return "The folder \(folder) will be copied." }
            return offer.detail
        }

        static func button(for step: SteamStep) -> String {
            switch step {
            case .add: Common.addSteam
            case .install: "Open Steam"
            case .open: Common.open
            }
        }

        static func button(for offer: Offer) -> String {
            // A game that needs Steam does better with Steam.
            if offer.blocked || offer.steam != nil { return tryAnyway }
            return offer.action == .open ? Common.open : install
        }

        static func chooseTitle(_ name: String) -> String { "Which one starts \(Common.quoted(name))?" }
        /// What a job waits to hear, for its details.
        static func question(of job: JobView) -> (title: String, detail: String, button: String) {
            switch job.question {
            case .password(let archive, _)?: (passwordTitle(archive), passwordDetail, enterPassword)
            case .unclear(let name)?, .newProgram(let name)?: ("Where does \(Common.quoted(name)) belong?", "Say it, and the installation goes on.", Home.choose)
            case nil: (chooseTitle(job.title), chooseDetail, Strings.title(of: .chooseProgram))
            }
        }
        static func chooseOneTitle(_ name: String) -> String { "Is this what starts \(Common.quoted(name))?" }
        static let chooseOneDetail = "Click it to open it. You can change it later."
        static let chooseDetail = "Click it, and the rest happens by itself. You can change it later."
        static let startFileDetail = "Click the one that should open. Saves and settings stay."
        /// "Launcher · Tools". A description that only repeats the name says nothing.
        static func detail(of file: FoundProgram) -> String {
            func bare(_ text: String) -> String { text.lowercased().filter { $0.isLetter || $0.isNumber } }
            let isEcho = bare(file.description) == bare((file.name as NSString).deletingPathExtension)
            return [isEcho ? "" : file.description, file.folder].filter { !$0.isEmpty }.joined(separator: " · ")
        }
        static func otherFileTitle(_ name: String) -> String { "Open another file of \(Common.quoted(name))" }
        static let otherFileDetail = "Opens it now. What starts the program stays the same."
        static let suggested = "Suggested"
        static let inUse = "In use now"
        static let anotherFile = "Another File…"
        static func allPrograms(_ count: Int) -> String { "Show all \(count) programs" }
        static func otherFiles(_ count: Int) -> String { "Other files (\(count))" }
        static let shown = "shown"
        static let hidden = "hidden"
        static let searchFiles = "Search files"
        static let clearSearch = "Clear Search"
        static func noFiles(_ search: String) -> String { "No file matches \(Common.quoted(search))." }
        static let continueButton = "Continue"
        static let choices = "Programs"

        static let enterPassword = "Enter Password…"

        // Something that was dropped on a program
        static func belongsTitle(_ name: String, _ program: String) -> String { "Add \(Common.quoted(name)) to \(Common.quoted(program))?" }
        static func belongsDetail(_ program: String, isNew: Bool) -> String {
            isNew ? "It looks like a program of its own." : "It could belong to \(Common.quoted(program)), or be a program of its own."
        }
        static func addTo(_ program: String) -> String { "Add to \(program)" }
        static let asNewProgram = "Install as a New Program"

        // Windows components
        static let componentsTitle = "Which program is it for?"
        static func componentsDetail(_ name: String) -> String {
            "\(Common.quoted(name)) holds only Windows components that other programs need."
        }
        static let needsIt = "Needs it"
        static let add = "Add"

        // An .exe without its folder, or a folder that is not complete
        static let filesMissing = "The files of this program are missing"
        static func folderIncomplete(_ folder: String) -> String { "\(Common.quoted(folder)) is not complete" }
        static func filesMissingDetail(_ file: String, _ missing: [String], isWholeFolder: Bool) -> String {
            let names = Common.list(missing, upTo: 4)
            return isWholeFolder
                ? "It needs \(names), which \(missing.count == 1 ? "is" : "are") not in its folder. The download may be incomplete, or it was not "
                    + "unpacked completely."
                : "\(Common.quoted(file)) needs what was beside it: \(names). Add the whole folder it came from instead."
        }
        static func notInIt(_ missing: String) -> UiMessage {
            UiMessage(
                code: "not-in-it", title: "\(Common.quoted(missing)) is not in it", body: "Choose another file, or the whole folder or archive.",
                actions: [.dismiss], detail: "", logPath: nil)
        }
        static let addAnyway = "Add Anyway"

        // An archive with a password
        static func passwordTitle(_ archive: String) -> String { "\(Common.quoted(archive)) needs a password" }
        static let passwordDetail = "The page you got it from usually shows it."
        static let password = "Password"
        static let passwordStays = "It is used once and not kept."
        static let wrongPassword = "That is not the password."

        static func accessTitle(file: String, program: String) -> String { "Open \(Common.quoted(file)) with \(Common.quoted(program))?" }
        static let accessDetail = "Your own file stays as it is. The program gets a copy, which you find later with Show Files."
        static func orUseFolder(_ folder: String) -> String { "Or let it look into the folder \(Common.quoted(folder)), where the file is." }
        static let allowWriting = "It may also change files there"

        static let takesLong = "Taking a while…"
        static let takesLongTitle = "This is taking a while"
        static let cancelling = "Canceling…"
        static let keepWaiting = "Keep Waiting"

        static func phase(_ phase: JobPhase) -> String {
            switch phase {
            case .waiting: "Waiting…"
            case .downloading: "Downloading…"
            case .preparing: "Preparing…"
            case .installing: "Installing…"
            case .finishing: "Finishing…"
            case .done: "Done"
            case .failed: notInstalled
            case .cancelled: "Canceled"
            }
        }

        /// What is done to a program that is there already has one word from start to end.
        static func work(_ job: JobView) -> String {
            switch job.work {
            case .adding where job.phase.isActive: "Adding files…"
            case .updating where job.phase.isActive: "Updating…"
            default: phase(job.phase)
            }
        }

        static let notInstalled = "Not installed"

        /// The line under the name on a card.
        static func words(for status: JobStatus, of job: JobView) -> String {
            let step = step(status, of: job)
            return status.fraction.map { "\(step) \($0.formatted(.percent.precision(.fractionLength(0))))" } ?? step
        }

        static func step(_ status: JobStatus, of job: JobView) -> String {
            switch status {
            case .queued, .working: work(job)
            case .quiet: takesLong
            case .asking: job.needsPassword ? "Needs a password" : "Needs your choice"
            case .cancelling: cancelling
            case .failed: notInstalled
            }
        }

        /// Over the bar in the details. A card asks about the quiet installer, so the bar only names the step.
        static func words(forProgressOf job: JobView, _ status: JobStatus) -> String {
            status == .cancelling ? cancelling : work(job)
        }

        /// Under the bar: what the core says about the step, or what the user can do. Nil when it would repeat the step.
        static func detail(of job: JobView, _ status: JobStatus) -> String? {
            switch status {
            case .queued: return "Starts when the current installation is finished."
            case .cancelling: return "Everything is put back as it was."
            case .quiet, .asking, .failed: return nil
            case .working: break
            }
            if job.phase == .installing, job.installerVisible { return "Follow the steps in the installer’s window." }
            return job.detail.isEmpty || "\(job.detail)…" == phase(job.phase) ? nil : job.detail
        }

        static func quiet(_ minutes: UInt32) -> String {
            "The installer has done nothing for \(minutes) minutes. It may be waiting for an answer in a window you cannot see. "
                + "Showing it starts the installation again."
        }

        static func component(for program: String) -> String { "A Windows component for \(program)" }
    }
}
