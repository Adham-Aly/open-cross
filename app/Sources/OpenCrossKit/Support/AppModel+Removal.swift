import CoreBindings

/// Removing everything of ours from the Mac, which ends with the app.
extension AppModel {
    enum Removal: Equatable {
        case measuring
        /// `hasChanged`: there is more than in the list that was shown before.
        case ready(RemovalView, hasChanged: Bool = false)
        case removing
        /// Something is left. It can be tried again, now or at the next start.
        case unfinished(UiMessage, filesToo: Bool)
        /// The files that were kept, and what is not ours. `someWereDeleted`: files, before the person wanted to keep them.
        case done(staying: [RemovalItem], someWereDeleted: Bool = false)

        /// There is no way back to the library.
        var hasBegun: Bool {
            switch self {
            case .measuring, .ready: false
            case .removing, .unfinished, .done: true
            }
        }

        /// Only quitting is left to do.
        var isOver: Bool {
            switch self {
            case .measuring, .ready, .removing: false
            case .unfinished, .done: true
            }
        }
    }

    var isLeaving: Bool { removal?.hasBegun ?? false }

    func askToRemoveEverything() async {
        guard removal == nil else { return }
        await perform(.settings) { [self] in
            removal = .measuring
            try await listForRemoval()
        }
    }

    private func listForRemoval(hasChanged: Bool = false) async throws {
        do {
            let view = try await core.removal()
            // The sheet may have been closed in the meantime.
            guard removal == .measuring else { return }
            removal = .ready(view, hasChanged: hasChanged)
            if hasChanged { desktop.announce(Strings.Removal.changed) }
        } catch {
            if removal == .measuring { removal = nil }
            throw error
        }
    }

    func removeEverything(filesToo: Bool) async {
        // What the person has read, whatever is ticked. Once it has begun nobody asks for it any more.
        if case .ready(let view, _)? = removal { agreedToRemove = view.goes + view.withFiles }
        await perform(.settings) { [self] in
            removal = .removing
            await beforeRemoval()
            do {
                let notOurs = try await core.removeEverything(filesToo: filesToo, shown: agreedToRemove)
                let kept = filesToo || hasDeletedFiles ? [] : keptFiles
                removal = .done(staying: kept + notOurs, someWereDeleted: hasDeletedFiles && !filesToo)
                desktop.announce(Strings.Removal.doneTitle)
            } catch CoreError.Failed(let message) where message.code == "not-removed" {
                if filesToo { hasDeletedFiles = true }
                removal = .unfinished(message, filesToo: filesToo)
            } catch CoreError.Failed(let message) where message.code == "removal-changed" {
                removal = .measuring
                afterRefusedRemoval()
                try await listForRemoval(hasChanged: true)
            } catch {
                // Nothing was removed, and everything goes on.
                removal = nil
                afterRefusedRemoval()
                await refresh()
                throw error
            }
        }
    }

    /// What stays because the person wants it.
    private var keptFiles: [RemovalItem] {
        agreedToRemove.filter { [.files, .leftFiles, .steamGames].contains($0.kind) }.outOfTheData(of: agreedToRemove)
    }
}

extension [RemovalItem] {
    /// To be shown. The saves of a damaged program are taken out of the data that goes, so theirs is no place where they stay.
    func outOfTheData(of all: [RemovalItem]) -> [RemovalItem] {
        guard let data = all.first(where: { $0.kind == .engine })?.path else { return self }
        return map { item in
            var item = item
            if item.path?.hasPrefix(data + "/") == true { item.path = nil }
            return item
        }
    }
}
