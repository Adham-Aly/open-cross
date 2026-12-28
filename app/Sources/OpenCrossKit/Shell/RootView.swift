import CoreBindings
import SwiftUI

/// The content of the main window: one page by state, plus the sheets and alerts that lie over it.
struct RootView: View {
    nonisolated static let minimumSize = CGSize(width: 580, height: 420)

    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var model = model
        page
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .frame(minWidth: Self.minimumSize.width, minHeight: Self.minimumSize.height)
            .navigationTitle(Brand.name)
            // Every page has the same bar, so that the buttons of the window and its title stay in place.
            .toolbar { ToolbarSpacer(.flexible) }
            .sheet(item: $model.sheet) { sheet in
                SheetContent(sheet: sheet).failureAlert(isPresenting: true)
            }
            .failureAlert(isPresenting: model.sheet == nil)
    }

    @ViewBuilder private var page: some View {
        switch model.screen {
        case .moveToApplications: MoveToApplicationsPage()
        case .starting: StartingPage()
        // The other copy comes forward and this one ends. A message would only flash by.
        case .cannotStart(let message) where message.code == "already-running": StartingPage()
        case .cannotStart(let message): CannotStartPage(message: message)
        case .welcome(let download, let disk): AddPanel(foot: .welcome(download: download, disk: disk)).modifier(NoteAtFoot())
        case .settingUp(let job): AddPanel(foot: .settingUp(job)).modifier(NoteAtFoot())
        case .setupFailed(let message, .job(let job)): AddPanel(foot: .failed(message, job)).modifier(NoteAtFoot())
        case .setupFailed(let message, _): BrokenEnginePage(message: message).modifier(NoteAtFoot())
        case .empty: AddPanel(foot: .steam).modifier(NoteAtFoot())
        case .library: LibraryPage()
        case .leaving: LeavingPage()
        }
    }
}

/// Which view belongs to which sheet. Also used to draw a sheet on its own.
struct SheetContent: View {
    @Environment(AppModel.self) private var model
    let sheet: AppModel.Sheet

    var body: some View {
        content.onChange(of: sheet) { before, now in
            // The sheet stays open and turns into another one, which VoiceOver does not notice by itself.
            guard case .checking = before else { return }
            switch now {
            case .add(let offer): model.desktop.announce(offer.missing.isEmpty ? Strings.Add.title(for: offer) : Strings.Add.filesMissing)
            case .components: model.desktop.announce(Strings.Add.componentsTitle)
            case .unreadable(_, let message): model.desktop.announce(message.title)
            default: break
            }
        }
    }

    @ViewBuilder private var content: some View {
        switch sheet {
        case .checking(let file): CheckingSheet(file: file)
        // One question can follow another so fast that the window keeps the sheet. The answers given in it must not stay.
        case .add(let offer) where !offer.missing.isEmpty: LoneProgramSheet(offer: offer)
        case .add(let offer): AddSheet(offer: offer).id(offer.path)
        case .unreadable(let file, let message): UnreadableSheet(file: file, message: message)
        case .belongs(let dropped): BelongsSheet(dropped: dropped)
        case .password(let job): PasswordSheet(job: job).id(job.id)
        case .components(let offer): ComponentsSheet(offer: offer).id(offer.path)
        case .whatToAdd: WhatToAddSheet()
        case .removeAdditions(let program): RemoveAdditionsSheet(program: program)
        case .choose(let job): ChooseSheet(.job(job), job.choices).id(job.id)
        case .startFile(let program, let files): ChooseSheet(.program(program), files).id(program.id)
        case .otherFile(let program, let files): ChooseSheet(.other(program), files).id("other \(program.id)")
        case .setupFiles(let program, let files): SetupFilesSheet(program: program, files: files).id(program.id)
        case .access(let program, let file): AccessSheet(program: program, file: file)
        case .fix(let program, let offer, let stage): FixSheet(program: program, offer: offer, stage: stage)
        case .delete(let program, let stage): DeleteSheet(program: program, stage: stage)
        case .savesBack(let program, let copy): SavesBackSheet(program: program, copy: copy)
        case .earlierSaves(let program, let isWorking): EarlierSavesSheet(program: program, isWorking: isWorking)
        case .undo(let program): UndoSheet(program: program)
        case .rename(let program): RenameSheet(program: program)
        case .advanced(let program): AdvancedSheet(program: program)
        case .command(let program): CommandSheet(program: program)
        case .report(let report): ReportSheet(report: report)
        }
    }
}
