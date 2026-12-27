import CoreBindings
import SwiftUI

/// The inspector for a selected job: progress, the question a quiet installer raises, or what went wrong.
struct JobDetails: View {
    @Environment(AppModel.self) private var model
    let job: JobView

    var body: some View {
        let status = model.status(of: job)
        DetailsPage(id: job.id, icon: model.icon(of: job), name: job.title) {
            if job.kind == .component, let program = job.program.flatMap(model.program) {
                Text(Strings.Add.component(for: program.name)).font(.callout).foregroundStyle(.quiet).padding(.top, 2)
            }
            if job.phase.isActive { cancel(status) }
        } sections: {
            JobSections(job: job)
        }
    }

    private func cancel(_ status: JobStatus) -> some View {
        AsyncButton(action: { await model.cancel(job) }) { Text(Strings.Common.cancel) }
            .buttonStyle(CardButtonStyle())
            .disabled(!job.canCancel || status == .cancelling)
            .padding(.top, 14)
    }
}

/// What a job does now, asks or could not do. In the details of the job, or of the program it changes.
struct JobSections: View {
    @Environment(AppModel.self) private var model
    let job: JobView

    var body: some View {
        let status = model.status(of: job)
        switch status {
        case .failed:
            if let message = job.message { DetailsGroup { ProblemText(message: message, subject: .job(job.id)) } }
        case .asking:
            DetailsGroup {
                let asked = Strings.Add.question(of: job)
                Question(title: asked.title, text: asked.detail) {
                    Button(asked.button) { model.attend(to: job) }.buttonStyle(.borderedProminent)
                }
            }
        case .quiet(let minutes):
            DetailsGroup { JobProgress(job: job, status: status) }
            DetailsGroup {
                Question(title: Strings.Add.takesLongTitle, text: Strings.Add.quiet(minutes)) {
                    Button(Strings.Add.keepWaiting) { model.keepWaiting(job) }
                    AsyncButton(Strings.title(of: .showInstaller)) { await model.showInstaller(job) }
                }
            }
        case .queued, .working, .cancelling:
            DetailsGroup { JobProgress(job: job, status: status) }
        }
    }
}

/// The step, a bar, and one line about it.
struct JobProgress: View {
    let job: JobView
    let status: JobStatus

    var body: some View {
        let words = Strings.Add.words(forProgressOf: job, status)
        VStack(alignment: .leading, spacing: 6) {
            Text(words)
            if status != .queued { ProgressBar(fraction: status.fraction, label: words) }
            if let detail = Strings.Add.detail(of: job, status) {
                // Digits of one width, because amounts count up.
                Text(detail).font(.callout).foregroundStyle(.quiet).monospacedDigit()
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Something only the user can answer.
private struct Question<Buttons: View>: View {
    let title: String
    let text: String
    @ViewBuilder let buttons: Buttons

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).bold().fixedSize(horizontal: false, vertical: true)
            Text(text).fixedSize(horizontal: false, vertical: true)
            ViewThatFits(in: .horizontal) {
                HStack { buttons }
                VStack(alignment: .leading) { buttons }
            }
            .padding(.top, 4)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
