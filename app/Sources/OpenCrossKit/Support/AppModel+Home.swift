import CoreBindings
import Foundation

/// The home screen: its cards, what is selected on it and what its keys and buttons do.
extension AppModel {
    // MARK: What is on it

    /// A search field for a few programs would only be in the way.
    var showsSearch: Bool { library.programs.count(where: \.shown) > 8 }

    /// Empty when nothing is searched. A search field that is not shown must not hide anything.
    var searchText: String { showsSearch ? search.trimmingCharacters(in: .whitespaces) : "" }

    var cards: [HomeCard] { searchText.isEmpty ? order.cards(of: shownLibrary) : order.found(searchText, in: shownLibrary) }

    /// What has a card or a row. A program shows at once that it is being opened, before the core has said so.
    var shownLibrary: Library {
        var shown = library
        shown.programs = library.programs.filter(\.shown).map(asShown)
        // They show on the card of the program they change.
        shown.jobs = library.jobs.filter { program(changedBy: $0) == nil }
        return shown
    }

    func asShown(_ program: ProgramView) -> ProgramView {
        guard program.state == .idle, opening.contains(program.id) else { return program }
        var program = program
        program.state = .starting
        return program
    }

    // MARK: Selection

    /// Whether this can still be selected, now that the library has changed.
    func exists(_ target: String) -> Bool {
        program(target) != nil || library.jobs.contains { $0.id == target && $0.hasCard } || target == HomeTarget.add
            || order.cards(of: shownLibrary).contains { [HomeTarget.more(of: $0.id), HomeTarget.fewer(of: $0.id)].contains(target) }
    }

    /// The card that was used last, so that Return opens it.
    func selectFirst() { selection = cards.first?.target }

    func showDetails(of target: String) {
        selection = target
        showsDetails = true
    }

    // MARK: What a card does

    /// The button of a card, which is also what Return and a double click press.
    func press(_ card: HomeCard.Lead) async {
        switch card {
        case .program(let program):
            selection = program.id
            if program.isFromNewer {
                showsDetails = true
            } else if let work = work(on: program), work.phase.isActive, !program.fixing {
                attend(to: work)
            } else if program.state != .starting {
                // While it opens there is no button.
                await open(program)
            }
        case .job(let job): attend(to: job)
        }
    }

    /// Return on whatever is selected.
    func press(_ target: String) async {
        if let program = program(target) {
            await press(.program(asShown(program)))
        } else if let job = job(target) {
            await press(.job(job))
        } else if target == HomeTarget.add {
            await chooseProgramsToAdd()
        } else if let card = cards.first(where: { HomeTarget.fewer(of: $0.id) == target }) {
            fold(card)
        }
    }

    /// Shows only the first programs again. What is hidden by that cannot stay selected.
    func fold(_ card: HomeCard) {
        expanded.remove(card.id)
        if selection != nil, card.others.contains(where: { $0.id == selection }) || selection == HomeTarget.fewer(of: card.id) {
            selection = card.target
        }
    }

    /// The first program whose name begins with what was typed.
    func select(startingWith letters: String) {
        let programs = cards.flatMap { card -> [(String, String)] in
            let lead = switch card.lead {
            case .job(let job): (job.id, job.title)
            case .program(let program): (program.id, program.name)
            }
            return [lead] + card.others.map { ($0.id, $0.name) }
        }
        let options: String.CompareOptions = [.anchored, .caseInsensitive, .diacriticInsensitive, .widthInsensitive]
        if let found = programs.first(where: { $0.1.range(of: letters, options: options, locale: .current) != nil }) { selection = found.0 }
    }
}
