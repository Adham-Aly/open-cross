import CoreBindings
import SwiftUI
import UniformTypeIdentifiers

/// A file or folder that is being dragged.
struct DraggedFile: Equatable, Sendable {
    let path: String
    var isFolder = false

    /// Of files that Windows runs, and of discs and parts of programs.
    static let programEndings: Set = ["exe", "msi", "iso", "bat", "cmd", "dll"]

    private var ending: String { URL(filePath: path).pathExtension.lowercased() }

    /// Something Windows runs, or a part of a program.
    var isProgram: Bool { !isFolder && Self.programEndings.contains(ending) }
    /// Something to open with a program. An archive can be that too, for a program that opens archives.
    var isDocument: Bool { !isFolder && !isProgram && !supportedTypes().contains(ending) }
}

extension DraggedFile {
    init?(_ url: URL) {
        guard url.isFileURL else { return nil }
        let isFolder = (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) ?? url.hasDirectoryPath
        self.init(path: url.path, isFolder: isFolder)
    }
}

/// What letting go would do.
enum DropAction: Equatable {
    /// Nil while it is still being looked at.
    case add([String], DropLook?)
    case give([String], to: ProgramView)
    case open(String, with: ProgramView)

    /// The one that takes the files, if it is not the library.
    var program: ProgramView? {
        switch self {
        case .add: nil
        case .give(_, let program), .open(_, let program): program
        }
    }

    /// Nothing can be done with it. Letting go says why.
    var isRefused: Bool { if case .add(_, .unusableFile) = self { true } else if case .add(_, .unusableFolder) = self { true } else { false } }
}

extension AppModel {
    /// A program gets whatever may belong to it, and opens one document. Everything else is added, and the core says so when it
    /// cannot be.
    func action(dropping files: [DraggedFile], on program: ProgramView?, look: DropLook? = nil) -> DropAction? {
        guard let first = files.first else { return nil }
        let paths = files.map(\.path)
        guard let program, canRun(.addTo, on: program) else { return .add(paths, look) }
        let isDocument = files.count == 1 && (program.opensArchives ? !first.isProgram : first.isDocument)
        // A game opens no documents: what looks like one is a mod.
        return isDocument && !first.isFolder && !program.isGame ? .open(first.path, with: program) : .give(paths, to: program)
    }

    func perform(_ action: DropAction) async {
        switch action {
        case .add(let files, _): add(files)
        case .give(let files, let program): await give(files, to: program)
        case .open(let file, let program): await open(file, with: program)
        }
    }
}

/// Takes files dropped anywhere on a view. It is one target that decides by the pointer's place, because separate targets
/// for the cards and the page would leave it to the system which of them is asked.
struct LibraryDrop: ViewModifier {
    nonisolated static let space = "library drop"

    @Environment(AppModel.self) private var model
    @Environment(\.captureStyle) private var captureStyle
    /// The program at a point of the view.
    var target: @MainActor (CGPoint) -> ProgramView.ID? = { _ in nil }
    /// Off where the view shows by itself that something is over it.
    var hasOutline = true
    @State private var drag = Drag()

    func body(content: Content) -> some View {
        let action = captureStyle?.dropped ?? model.action(dropping: drag.files, on: drag.program.flatMap(model.program), look: drag.look)
        content
            .environment(\.dropAction, action)
            .overlay { if hasOutline, let action { DropOutline(action: action) } }
            .coordinateSpace(.named(Self.space))
            .onDrop(of: [.fileURL], delegate: Delegate(model: model, target: target, drag: $drag))
    }

    struct Drag: Equatable {
        var files: [DraggedFile] = []
        var look: DropLook?
        var program: ProgramView.ID?
        var isInside = false
    }

    private struct Delegate: DropDelegate {
        let model: AppModel
        let target: @MainActor (CGPoint) -> ProgramView.ID?
        @Binding var drag: Drag

        func dropEntered(info: DropInfo) {
            drag = Drag(program: target(info.location), isInside: true)
            let providers = info.itemProviders(for: [.fileURL])
            Task {
                let files = await Self.files(of: providers)
                guard drag.isInside else { return }
                drag.files = files
                let look = await model.look(at: files.map(\.path))
                if drag.isInside, drag.files == files { drag.look = look }
            }
        }

        func dropUpdated(info: DropInfo) -> DropProposal? {
            let program = target(info.location)
            if drag.program != program { drag.program = program }
            return DropProposal(operation: .copy)
        }

        func dropExited(info: DropInfo) { drag = Drag() }

        func performDrop(info: DropInfo) -> Bool {
            // Where it was shown to go, whatever has moved below the pointer since.
            let program = drag.program
            let providers = info.itemProviders(for: [.fileURL])
            drag = Drag()
            Task {
                let files = await Self.files(of: providers)
                guard let action = model.action(dropping: files, on: program.flatMap(model.program)) else { return }
                await model.perform(action)
            }
            return true
        }

        private static func files(of providers: [NSItemProvider]) async -> [DraggedFile] {
            var files: [DraggedFile] = []
            for provider in providers {
                let url = await withCheckedContinuation { done in
                    _ = provider.loadObject(ofClass: URL.self) { url, _ in done.resume(returning: url) }
                }
                if let file = url.flatMap(DraggedFile.init) { files.append(file) }
            }
            return files
        }
    }
}

extension EnvironmentValues {
    /// What the files over the page would do, for the view that shows it.
    @Entry var dropAction: DropAction?
}

/// Says what letting go does. The page is outlined, or the card the file would go to outlines itself.
private struct DropOutline: View {
    let action: DropAction

    var body: some View {
        let colour = action.isRefused ? AnyShapeStyle(Color.gray) : AnyShapeStyle(.tint)
        ZStack(alignment: .bottom) {
            if action.program == nil {
                RoundedRectangle(cornerRadius: 22, style: .continuous).fill(colour.opacity(0.1)).strokeBorder(colour, lineWidth: 3)
            } else {
                Color.clear
            }
            Label(Strings.Drop.words(action), systemImage: symbol).font(.headline).lineLimit(1).truncationMode(.middle).foregroundStyle(.white)
                .padding(.horizontal, 18).frame(height: 38)
                // Grey is too light for white words by itself.
                .background(action.isRefused ? AnyShapeStyle(Color(white: 0.38)) : colour, in: .capsule)
                .padding(.horizontal, 22).padding(.bottom, 22)
        }
        .padding(4)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private var symbol: String {
        if action.isRefused { return "nosign" }
        return if case .open = action { "arrow.up.forward.app.fill" } else { "plus.circle.fill" }
    }
}
