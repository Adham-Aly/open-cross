import CoreBindings

/// How far the whole set-up is. The core counts every step from nothing again; here they are parts of one way that never goes back.
struct SetupFraction: Equatable {
    /// Where a step begins and how much of the way it is.
    private struct Part {
        let start: Double
        let length: Double
    }

    private var job: JobView.ID?
    private var hasDownload = false
    private(set) var fraction = 0.0

    mutating func update(_ new: JobView) {
        if new.id != job { self = SetupFraction(job: new.id) }
        if new.phase == .downloading { hasDownload = true }
        guard let part = part(of: new) else { return }
        fraction = max(fraction, part.start + part.length * min(max(new.fraction ?? 0, 0), 1))
    }

    /// By the time each takes on an ordinary connection.
    private func part(of job: JobView) -> Part? {
        let download = hasDownload ? 0.6 : 0
        let rest = 1 - download
        switch (job.phase, job.detail) {
        case (.downloading, _): return Part(start: 0, length: download)
        // Between two downloads, or before all of them.
        case (.waiting, _), (.preparing, "Checking"): return nil
        case (.preparing, "Unpacking"): return Part(start: download, length: rest * 0.35)
        case (.preparing, _): return Part(start: download + rest * 0.35, length: rest * 0.6)
        case (.installing, _), (.finishing, _): return Part(start: 1 - rest * 0.05, length: 0)
        case (.done, _): return Part(start: 1, length: 0)
        case (.failed, _), (.cancelled, _): return nil
        }
    }
}
