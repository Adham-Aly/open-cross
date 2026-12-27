import Foundation
import Testing

@testable import OpenCrossKit

/// With small signed apps in a folder of the test.
@Suite struct UpdateFilesTests {
    private static let id = "local.opencross.files-test"
    private let home = FileManager.default.temporaryDirectory.appending(path: "update-\(UUID().uuidString)")
    private var files: UpdateFiles { UpdateFiles(app: home.appending(path: "here/OpenCross.app"), bundleID: Self.id, caches: home.appending(path: "caches")) }

    private func tool(_ path: String, _ arguments: String...) throws {
        let process = Process()
        process.executableURL = URL(filePath: path)
        process.arguments = arguments
        process.standardError = FileHandle.nullDevice
        try process.run()
        process.waitUntilExit()
        try #require(process.terminationStatus == 0)
    }

    private func app(in folder: String, version: String, id: String = id, minimum: String = "26.0") throws -> URL {
        let app = home.appending(path: folder).appending(path: "OpenCross.app"), contents = app.appending(path: "Contents")
        try FileManager.default.createDirectory(at: contents.appending(path: "MacOS"), withIntermediateDirectories: true)
        try tool("/usr/bin/lipo", "/usr/bin/true", "-thin", "arm64e", "-output", contents.appending(path: "MacOS/OpenCross").path)
        let info = [
            "CFBundleIdentifier": id, "CFBundleVersion": version, "CFBundleExecutable": "OpenCross", "CFBundlePackageType": "APPL",
            "LSMinimumSystemVersion": minimum,
        ]
        try PropertyListSerialization.data(fromPropertyList: info, format: .xml, options: 0).write(to: contents.appending(path: "Info.plist"))
        try tool("/usr/bin/codesign", "-f", "-s", "-", app.path)
        return app
    }

    private func packed(_ folder: String) throws -> URL {
        let archive = home.appending(path: "\(UUID().uuidString).zip")
        try tool("/usr/bin/ditto", "-c", "-k", home.appending(path: folder).path, archive.path)
        return archive
    }

    private func release(_ version: String) -> Release { Release(version: version, notes: "", archive: home, size: 1, sha256: "") }

    @Test func theNewAppTakesThePlaceOfTheOld() async throws {
        defer { try? FileManager.default.removeItem(at: home) }
        let here = try app(in: "here", version: "1.0")
        _ = try app(in: "new", version: "1.1")
        try files.canReplace()
        let new = try await files.unpack(packed("new"), of: release("1.1"))
        let old = try files.replace(with: new)
        try files.check(here, version: "1.1")
        try files.check(old, version: "1.0")
        // And back.
        try files.check(files.replace(with: old), version: "1.1")
        try files.check(here, version: "1.0")
    }

    @Test func nothingElseIsTaken() async throws {
        defer { try? FileManager.default.removeItem(at: home) }
        _ = try app(in: "other", version: "1.1", id: "com.example.other")
        _ = try app(in: "older", version: "0.9")
        let changed = try app(in: "changed", version: "1.1")
        try Data("x".utf8).write(to: changed.appending(path: "Contents/MacOS/more"))
        _ = try app(in: "beside", version: "1.1")
        try Data().write(to: home.appending(path: "beside/more"))
        for folder in ["other", "older", "changed", "beside"] {
            let archive = try packed(folder)
            await #expect(throws: UpdateFault.refused, "\(folder)") { try await files.unpack(archive, of: release("1.1")) }
        }
        let nonsense = home.appending(path: "nonsense.zip")
        try Data("no archive".utf8).write(to: nonsense)
        await #expect(throws: UpdateFault.refused) { try await files.unpack(nonsense, of: release("1.1")) }
        _ = try app(in: "later", version: "1.1", minimum: "99.0")
        let later = try packed("later")
        await #expect(throws: UpdateFault.needsMacOS("99.0")) { try await files.unpack(later, of: release("1.1")) }
    }

    @Test func aFolderOfSomebodyElseIsLeftAlone() throws {
        defer { try? FileManager.default.removeItem(at: home) }
        #expect(throws: UpdateFault.notAllowed) { try UpdateFiles(app: URL(filePath: "/Library/OpenCross.app"), bundleID: Self.id, caches: home).canReplace() }
    }
}
