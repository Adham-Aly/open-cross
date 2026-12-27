import CoreBindings
import SwiftUI

/// Settings almost nobody needs. A draft until Done, so that Cancel and Escape change nothing.
struct AdvancedSheet: View {
    @Environment(AppModel.self) private var model
    let program: ProgramView
    @State private var draft: AdvancedDraft
    @State private var asksToRestart = false
    @FocusState private var focus: Field?

    private enum Field: Hashable {
        case graphics, arguments
        case variable(UUID)
    }

    init(program: ProgramView) {
        self.program = program
        _draft = State(initialValue: AdvancedDraft(program.settings))
    }

    var body: some View {
        VStack(spacing: 0) {
            ProgramHeader(program: program, title: Strings.Program.advancedTitle, detail: program.name).padding(20)
            Divider()
            Form {
                graphics
                behaviour
                startOptions
                tools
                files
            }
            .formStyle(.grouped)
            .capturable()
            Divider()
            footer.padding(20)
        }
        .frame(width: 520)
        .frame(minHeight: 420, idealHeight: 620, maxHeight: .infinity)
        .defaultFocus($focus, .graphics)
    }

    private var footer: some View {
        HStack {
            Button(Strings.Program.restoreDefaults) { draft.restoreDefaults() }.disabled(draft.isDefault)
            Group {
                if draft.canBeSaved {
                    Text(Strings.Program.nextTime).font(.caption).foregroundStyle(.quiet)
                } else {
                    Caution(text: Strings.Program.cannotSave)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 4)
            Button(Strings.Common.cancel, role: .cancel) { model.sheet = nil }.keyboardShortcut(.cancelAction)
            AsyncButton(Strings.Common.done) { await model.save(draft.result, for: program) }
                .keyboardShortcut(.defaultAction).disabled(!draft.canBeSaved)
        }
    }

    // MARK: Groups

    private var graphics: some View {
        let inUse = program.graphicsInUse
        return Section {
            Picker(Strings.Program.graphicsEngine, selection: graphicsChoice) {
                ForEach(Strings.Program.graphicsChoices(for: program), id: \.0) { choice in
                    // What it uses is only known of the setting that is saved.
                    let isNow = choice.0 == "automatic" && program.settings.graphics == "automatic"
                    Text(isNow ? Strings.Program.automatic(using: inUse?.set ?? .usual) : choice.1).tag(choice.0)
                }
            }
            .focused($focus, equals: .graphics)
            Toggle(Strings.Program.hideDirect3D12, isOn: $draft.settings.hideDirect3d12)
            Toggle(Strings.Program.appleOpenGL, isOn: $draft.settings.appleOpengl)
            Toggle(Strings.Program.overlay, isOn: $draft.settings.performanceOverlay)
        } header: {
            HStack {
                Text(Strings.Program.graphics)
                Spacer()
                HelpButton(topic: program.hasAlternativeGraphics ? .graphics : .graphicsOfOlderEngine, now: inUse.flatMap(Strings.Program.reason))
            }
        }
    }

    /// What was chosen with another engine and is not in this one works like the automatic setting. It stays, for that other engine.
    private var graphicsChoice: Binding<String> {
        let choices = Strings.Program.graphicsChoices(for: program).map(\.0)
        return Binding {
            choices.contains(draft.settings.graphics) ? draft.settings.graphics : choices[0]
        } set: {
            draft.settings.graphics = $0
        }
    }

    private var behaviour: some View {
        Section {
            Picker(Strings.Program.language, selection: $draft.settings.language) {
                Text(Strings.Program.sameAsMac).tag("")
                Divider()
                ForEach(LanguageChoice.all(with: program.settings.language)) { Text($0.name).tag($0.id) }
            }
            Picker(Strings.Program.arithmetic, selection: $draft.settings.maths) { choices(Strings.Program.arithmeticChoices) }
            Toggle(Strings.Program.olderPrograms, isOn: $draft.settings.oldProgramMode)
            Toggle(isOn: $draft.settings.fastSync) {
                Text(Strings.Program.fastSync)
                Text(Strings.Program.fastSyncDetail)
            }
        } header: {
            Text(Strings.Program.behavior)
        } footer: {
            if !model.otherPrograms(deletedWith: program).isEmpty {
                Text(Strings.Program.sharedSettings).frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    private var startOptions: some View {
        Section(Strings.Program.startOptions) {
            VStack(alignment: .leading, spacing: 6) {
                TextField(Strings.Program.arguments, text: $draft.settings.arguments, prompt: Text(Strings.Program.argumentsExample))
                    .focused($focus, equals: .arguments)
                if let refusal = draft.argumentsRefusal { Caution(text: refusal) }
            }
            LabeledContent {
                Button(Strings.Program.addVariable, action: addVariable)
            } label: {
                Text(Strings.Program.environment)
                Text(Strings.Program.environmentDetail)
            }
            ForEach($draft.variables) { $variable in
                VStack(alignment: .leading, spacing: 6) {
                    row(for: $variable)
                    if let refusal = draft.refusal(of: variable) { Caution(text: refusal) }
                }
            }
        }
    }

    private func row(for variable: Binding<AdvancedDraft.Variable>) -> some View {
        HStack(spacing: 8) {
            TextField(Strings.Program.name, text: variable.name, prompt: Text(Strings.Program.name))
                .focused($focus, equals: .variable(variable.wrappedValue.id))
                .frame(width: 160)
            Text(verbatim: "=").foregroundStyle(.secondary).accessibilityHidden(true)
            TextField(Strings.Program.value(of: variable.wrappedValue.trimmedName), text: variable.value, prompt: Text(Strings.Program.value))
            Button {
                draft.variables.removeAll { $0.id == variable.wrappedValue.id }
            } label: {
                Label(Strings.Program.removeVariable(variable.wrappedValue.trimmedName), systemImage: "minus.circle")
                    .labelStyle(.iconOnly)
            }
            .buttonStyle(.borderless)
        }
        .labelsHidden()
        .textFieldStyle(.roundedBorder)
    }

    private var tools: some View {
        Section(Strings.Program.windowsTools) {
            Grid(horizontalSpacing: 8, verticalSpacing: 8) {
                GridRow {
                    tool(.settings)
                    tool(.taskManager)
                }
                GridRow {
                    tool(.controllers)
                    tool(.registry)
                }
                GridRow {
                    AsyncButton {
                        asksToRestart = !model.openPrograms(with: program).isEmpty
                        if !asksToRestart { await model.run(.restart, in: program) }
                    } label: {
                        GridLabel(Strings.Program.title(of: .restart))
                    }
                    Button { model.sheet = .command(edited) } label: {
                        GridLabel(Strings.Program.runCommand)
                    }
                }
            }
            .confirmationDialog(Strings.Program.restartTitle(program.name), isPresented: $asksToRestart) {
                Button(Strings.Program.title(of: .restart), role: .destructive) { Task { await model.run(.restart, in: program) } }
            } message: {
                Text(Strings.Program.closedFirst(model.openPrograms(with: program).map(\.name)))
            }
        }
    }

    private func tool(_ tool: WindowsTool) -> some View {
        AsyncButton { await model.run(tool, in: program) } label: { GridLabel(Strings.Program.title(of: tool)) }
    }

    /// With what is not saved yet, for a sheet that leads back here.
    private var edited: ProgramView {
        var edited = program
        edited.settings = draft.result
        return edited
    }

    private var files: some View {
        Section(Strings.Program.files) {
            Grid(horizontalSpacing: 8, verticalSpacing: 8) {
                GridRow {
                    AsyncButton { await model.showCDrive(of: program) } label: { GridLabel(Strings.Program.openCDrive) }
                    AsyncButton { await model.showLog(of: .program(program.id)) } label: { GridLabel(Strings.title(of: .showLog)) }
                }
                GridRow {
                    AsyncButton {
                        model.sheet = .advanced(edited)
                        await model.showReport(of: .program(program.id))
                    } label: {
                        GridLabel(Strings.title(of: .copyReport))
                    }
                    // Two copies of Steam cannot share the folder with its games.
                    if !program.isSteam, !program.isSteamGame {
                        ConfirmingButton(Strings.Program.duplicate, done: Strings.Program.duplicated, fillsWidth: true) {
                            await model.duplicate(program)
                        }
                    }
                }
            }
        }
    }

    private func choices(_ list: [(String, String)]) -> some View {
        ForEach(list, id: \.0) { Text($0.1).tag($0.0) }
    }

    // MARK: Actions

    private func addVariable() {
        let variable = AdvancedDraft.Variable()
        draft.variables.append(variable)
        focus = .variable(variable.id)
    }
}

/// Makes a button as wide as its column.
private struct GridLabel: View {
    let title: String

    init(_ title: String) { self.title = title }

    var body: some View { Text(title).frame(maxWidth: .infinity) }
}
