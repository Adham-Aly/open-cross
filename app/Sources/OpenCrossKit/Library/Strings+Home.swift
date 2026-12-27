import CoreBindings
import Foundation

extension Strings {
    /// The cards.
    enum Home {
        static let addTitle = "Add a Program"
        static let addDetail = "Drop a game or app here"
        static let addHint = "Offers a folder, an archive, and an installer or executable. You can also drop one on this window."

        static func copied(_ name: String) -> String { "\(name) was copied into \(Brand.name). You can delete the original." }

        static let running = "Running"
        static let noWindow = "No window"
        static let opening = "Opening…"
        static let fixing = "Fixing a problem…"
        static let reopening = "Opening again…"
        static let updating = "Updating…"
        static let needsAttention = "Needs attention"
        static let notResponding = "Not responding"
        static func done(_ work: JobWork) -> String {
            switch work {
            case .installing: "Installed"
            case .adding: "Files added"
            case .updating: "Updated"
            }
        }
        /// Never opened.
        static let new = "New"
        static let show = "Show"
        static let play = "Play"
        static let choose = "Choose…"
        static let enterPassword = "Password…"
        static let seeWhy = "See Why"
        static let more = "More"
        static func more(_ count: Int) -> String { "\(count) More" }
        static let showFewer = "Show Fewer"

        static func status(of program: ProgramView, idle: String?, now: Date) -> String {
            switch program.state {
            case .running: program.isWithoutWindow ? noWindow : running
            case .starting: opening
            case .idle: idle ?? program.lastOpened.map { Format.day($0, now: now) } ?? new
            }
        }

        /// Nil for a card of one program.
        static func count(of card: HomeCard) -> String? {
            guard case .program(let lead) = card.lead, lead.isSteam && !lead.isSteamGame || !card.others.isEmpty else { return nil }
            return lead.isSteam ? games(card.others.count) : "\(card.others.count + 1) programs"
        }

        private static func games(_ count: Int) -> String { count == 0 ? "No games yet" : count == 1 ? "1 game" : "\(count) games" }

        static func showAll(of card: HomeCard) -> String { "Show All \(count(of: card) ?? "")" }
        static func showMore(_ hidden: Int, of card: HomeCard) -> String {
            guard case .program(let lead) = card.lead, lead.isSteam else { return "Show \(hidden) more programs" }
            return "Show \(hidden) more games"
        }

        // MARK: VoiceOver

        struct Spoken: Equatable {
            let label: String
            let value: String
            let hint: String
        }

        /// `card`: the name of the card whose row it is. `work`: what is being done to it.
        static func spoken(_ program: ProgramView, work: String? = nil, in card: String? = nil, count: String? = nil, now: Date) -> Spoken {
            let state =
                if program.fixing {
                    fixing.lowercased()
                } else if program.reopening {
                    reopening.lowercased()
                } else if let work {
                    work.lowercased()
                } else if program.problem != nil || program.isStalled {
                    needsAttention.lowercased()
                } else if program.isStuck {
                    notResponding.lowercased()
                } else {
                    switch program.state {
                    case .running: (program.isWithoutWindow ? noWindow : running).lowercased()
                    case .starting: opening.lowercased()
                    case .idle: program.lastOpened.map { "opened \(Format.dayInSentence($0, now: now))" } ?? "not opened yet"
                    }
                }
            return Spoken(
                label: program.name, value: [card.map { "in \($0)" }, state, count].compactMap(\.self).joined(separator: ", "),
                hint: work != nil ? "Shows its details." : program.state == .running ? "Shows its window." : program.state == .starting ? "" : "Opens it.")
        }

        static func spoken(_ job: JobView, _ status: JobStatus) -> Spoken {
            Spoken(
                label: "\(job.title), \(Add.step(status, of: job).lowercased())",
                value: status.fraction.map { "\($0.formatted(.percent.precision(.fractionLength(0))))" } ?? "",
                hint: status == .asking ? "Asks you to choose." : "Shows its details.")
        }
    }
}
