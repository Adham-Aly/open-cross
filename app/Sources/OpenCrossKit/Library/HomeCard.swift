import CoreBindings
import Foundation

/// What one card of the home screen stands for: a job, or everything that was installed together.
struct HomeCard: Identifiable, Equatable {
    enum Lead: Equatable {
        case job(JobView)
        case program(ProgramView)
    }

    /// Stays the same when a job becomes its program, so that the card changes in place.
    let id: String
    let lead: Lead
    /// Steam's games, or what else the installer brought.
    var others: [ProgramView] = []

    /// What is selected with the card.
    var target: String {
        switch lead {
        case .job(let job): job.id
        case .program(let program): program.id
        }
    }

    /// Whether this is one of its rows.
    func contains(_ target: String?) -> Bool {
        others.contains { $0.id == target } || target == HomeTarget.more(of: id) || target == HomeTarget.fewer(of: id)
    }
}

/// What can be selected besides programs and jobs. The core's IDs never look like these.
enum HomeTarget {
    static let add = "add"
    static func more(of card: HomeCard.ID) -> String { "more of \(card)" }
    static func fewer(of card: HomeCard.ID) -> String { "fewer of \(card)" }
}

/// Where everything stands on the home screen. While the window is in front nothing changes its place by itself: a card must not
/// slide away under the pointer that has just pressed Open.
struct HomeOrder {
    /// Job and group IDs. A group is a bottle, or a program that stands alone although its bottle has more.
    private var cards: [String] = []
    private var programs: [ProgramView.ID] = []
    /// The jobs that programs came from while the app ran, by group.
    private var origins: [String: JobView.ID] = [:]
    /// When programs came while the app ran, in seconds since 1970. A new program is as recent as one that was just opened.
    private var arrivals: [ProgramView.ID: UInt64] = [:]
    private var isEmpty = true

    /// `library` has only what is shown, and the jobs that ended.
    mutating func update(_ library: Library, keepingPlaces: Bool, now: Date = .now) {
        // The window is there before the library is read. What comes then is not new.
        guard !isEmpty || !library.programs.isEmpty || !library.jobs.isEmpty else { return }
        let shown = library.programs
        let groups = Self.groups(of: shown)
        let jobs = library.jobs.filter(\.hasCard).map(\.id)
        let come = shown.filter { !programs.contains($0.id) }
        if !isEmpty { for program in come { arrivals[program.id] = UInt64(now.timeIntervalSince1970) } }
        // Nothing has a place yet when the library is read for the first time.
        let keepsPlaces = keepingPlaces && !isEmpty
        isEmpty = false

        for job in library.jobs where job.phase == .done {
            guard let group = job.added.lazy.compactMap({ groups[$0] }).first, let place = cards.firstIndex(of: job.id) else { continue }
            if cards.contains(group) {
                cards.remove(at: place)
            } else {
                cards[place] = group
                origins[group] = job.id
            }
        }

        let sorted = shown.sorted(by: isBefore).map(\.id)
        if keepsPlaces {
            let new = Set(come.map(\.id)), left = Set(sorted)
            programs = sorted.filter(new.contains) + programs.filter { left.contains($0) && !new.contains($0) }
        } else {
            programs = sorted
        }
        var all: [String] = []
        for group in programs.compactMap({ groups[$0] }) where !all.contains(group) { all.append(group) }
        if keepsPlaces {
            cards.removeAll { !all.contains($0) && !jobs.contains($0) }
            // A new job comes after the others, and a new program after the jobs.
            let place = (cards.lastIndex(where: jobs.contains) ?? -1) + 1
            cards.insert(contentsOf: (jobs + all).filter { !cards.contains($0) }, at: place)
        } else {
            cards = jobs + all
        }
    }

    private func isBefore(_ a: ProgramView, _ b: ProgramView) -> Bool {
        if a.isBusy != b.isBusy { return a.isBusy }
        let (first, second) = (lastUse(of: a), lastUse(of: b))
        if first != second { return first > second }
        return a.name.localizedStandardCompare(b.name) == .orderedAscending
    }

    private func lastUse(of program: ProgramView) -> UInt64 { max(program.lastOpened ?? 0, arrivals[program.id] ?? 0) }

    /// By program. When somebody has hidden Steam, its games stand for themselves.
    private static func groups(of shown: [ProgramView]) -> [ProgramView.ID: String] {
        let led = Set(shown.lazy.filter(\.isMain).map(\.bottle))
        return Dictionary(uniqueKeysWithValues: shown.map { ($0.id, led.contains($0.bottle) ? $0.bottle : $0.id) })
    }

    /// `library` is the one of the last update.
    func cards(of library: Library) -> [HomeCard] {
        let groups = Self.groups(of: library.programs)
        let known = Dictionary(uniqueKeysWithValues: library.programs.map { ($0.id, $0) })
        var members: [String: [ProgramView]] = [:]
        for program in programs.compactMap({ known[$0] }) { members[groups[program.id] ?? "", default: []].append(program) }
        return cards.compactMap { id in
            if let job = library.jobs.first(where: { $0.id == id }) { return HomeCard(id: id, lead: .job(job)) }
            guard let members = members[id], let lead = members.first(where: \.isMain) ?? members.first else { return nil }
            return HomeCard(id: origins[id] ?? id, lead: .program(lead), others: members.filter { $0.id != lead.id })
        }
    }

    /// While searching, every program found has a card of its own.
    func found(_ words: String, in library: Library) -> [HomeCard] {
        cards(of: library).flatMap { card in
            [HomeCard(id: card.id, lead: card.lead)] + card.others.map { HomeCard(id: $0.id, lead: .program($0)) }
        }
        .filter { card in
            switch card.lead {
            case .job(let job): job.title.localizedStandardContains(words)
            case .program(let program): program.name.localizedStandardContains(words)
            }
        }
    }
}
