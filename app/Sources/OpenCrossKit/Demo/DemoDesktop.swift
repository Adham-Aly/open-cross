/// Panels answer by themselves and nothing outside the app happens. It remembers what it was asked.
@MainActor final class DemoDesktop: Desktop {
    enum Action: Equatable {
        case activate, activateOtherCopy, quit, openSoftwareUpdate
        case reveal(String)
        case openLog(String)
        case copy(String)
        case notify(String)
        case announce(String)
        case forgetPreferences
    }

    var isActive = true
    var programs = ["/Users/you/Downloads/Paint Setup.exe"]
    var files = ["/Users/you/Downloads/fmod.dll"]
    var file: String? = "/Users/you/Documents/letter.txt"
    var folder: String? = "/Users/you/Games"
    var folderIsWritable = false
    private(set) var actions: [Action] = []
    private(set) var panels = 0
    /// What the last panel for programs was to offer.
    private(set) var kind: AddKind?

    func activate() { actions.append(.activate) }
    func activateOtherCopy() { actions.append(.activateOtherCopy) }
    func quit() { actions.append(.quit) }
    func choosePrograms(_ kind: AddKind?, message: String) async -> [String] {
        panels += 1
        self.kind = kind
        await Task.yield()
        return programs
    }
    func chooseAnything(message: String) async -> [String] {
        panels += 1
        return files
    }
    func chooseFile(message: String) async -> String? { file }
    func chooseFileOrFolder(message: String) async -> String? { file }
    func chooseProgramFile(message: String, in folder: String?) async -> String? { folder.map { "\($0)/Other.exe" } ?? file }
    var hasToldAboutCopies = false
    func chooseFolder(message: String) async -> String? { folder }
    func chooseSharedFolder(message: String) async -> SharedFolder? {
        folder.map { SharedFolder(path: $0, writable: folderIsWritable) }
    }
    func reveal(_ path: String) { actions.append(.reveal(path)) }
    func openLog(_ path: String) { actions.append(.openLog(path)) }
    func openSoftwareUpdate() { actions.append(.openSoftwareUpdate) }
    func copy(_ text: String) { actions.append(.copy(text)) }
    func notify(title: String, body: String) { actions.append(.notify(title)) }
    func announce(_ text: String) { actions.append(.announce(text)) }
    func forgetPreferences() async { actions.append(.forgetPreferences) }
}
