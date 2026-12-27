import CoreBindings

/// What a job wants to tell, the same on its card and in its details.
enum JobStatus: Equatable {
    /// Its turn comes after another job.
    case queued
    /// Nil: it is not known how far it is.
    case working(fraction: Double?)
    /// A hidden installer that does nothing. It may be waiting for an answer nobody can see.
    case quiet(minutes: UInt32)
    /// Stands still until the user has answered a question.
    case asking
    case cancelling
    case failed

    var fraction: Double? {
        if case .working(let fraction) = self { fraction } else { nil }
    }

    /// Something is not as it should be.
    var needsAttention: Bool {
        switch self {
        case .quiet, .failed: true
        case .queued, .working, .asking, .cancelling: false
        }
    }
}

extension AppModel {
    func status(of job: JobView) -> JobStatus {
        if !job.phase.isActive { return .failed }
        if job.cancelling { return .cancelling }
        if job.needsAnswer { return .asking }
        if seemsStuck(job) { return .quiet(minutes: job.quietMinutes) }
        return job.phase == .waiting ? .queued : .working(fraction: job.fraction)
    }

    /// A component has no picture of its own: it is there for a program, which has one.
    func icon(of job: JobView) -> ProgramIcon.Source {
        .file(job.iconPath ?? job.program.flatMap(program)?.iconPath)
    }
}
