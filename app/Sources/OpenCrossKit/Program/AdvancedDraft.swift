import CoreBindings
import Foundation

/// The settings as they stand in the Advanced sheet, which can hold things that cannot be saved yet.
struct AdvancedDraft: Equatable {
    struct Variable: Identifiable, Equatable {
        let id = UUID()
        var name = ""
        var value = ""

        var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
        /// A row that was added and not used is no mistake.
        var isEmpty: Bool { trimmedName.isEmpty && value.isEmpty }
    }

    var settings: SettingsView
    var variables: [Variable]

    init(_ settings: SettingsView) {
        self.settings = settings
        variables = settings.environment.map {
            let parts = $0.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
            return Variable(name: String(parts[0]), value: parts.count > 1 ? String(parts[1]) : "")
        }
    }

    /// What the core gets, and what the sheet can start from again.
    var result: SettingsView {
        var result = settings
        result.arguments = settings.arguments.trimmingCharacters(in: .whitespaces)
        result.environment = variables.filter { !$0.isEmpty }.map { "\($0.trimmedName)=\($0.value)" }
        return result
    }

    /// Everything of this sheet but the arguments: they can come from the installer's own shortcut, and without them some programs
    /// do not start. High resolution has its switch in the details, not here.
    private var defaults: SettingsView {
        var defaults = SettingsView.defaults
        defaults.highResolution = settings.highResolution
        defaults.arguments = settings.arguments
        return defaults
    }

    var isDefault: Bool { settings == defaults && variables.allSatisfy(\.isEmpty) }

    mutating func restoreDefaults() { self = AdvancedDraft(defaults) }

    // MARK: What cannot be saved

    var argumentsRefusal: String? { settings.arguments.hasControlCharacters ? Strings.Program.argumentsOneLine : nil }

    /// Names that belong to the engine are the core's to refuse.
    func refusal(of variable: Variable) -> String? {
        guard !variable.isEmpty else { return nil }
        let name = variable.trimmedName
        if name.isEmpty { return Strings.Program.variableNeedsName }
        if name.contains("=") { return Strings.Program.variableHasEquals }
        if name.hasControlCharacters || variable.value.hasControlCharacters { return Strings.Program.variableOneLine }
        // Windows does not tell upper and lower case apart here. The first one is right, the later ones are not.
        let first = variables.first { $0.trimmedName.caseInsensitiveCompare(name) == .orderedSame }
        return first?.id == variable.id ? nil : Strings.Program.variableTwice(name)
    }

    var canBeSaved: Bool { argumentsRefusal == nil && variables.allSatisfy { refusal(of: $0) == nil } }
}
