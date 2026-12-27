import CoreServices
import CryptoKit
import Foundation
import Security

/// The files of an update: loads the archive, unpacks it, checks what is in it and puts it in the place of the app.
struct UpdateFiles: Sendable {
    /// The app that is replaced.
    let app: URL
    let bundleID: String
    /// Ours alone, and nothing in it outlasts an update.
    let folder: URL

    private static let largestUnpacked = 4 << 30

    /// In the caches of the app: Windows programs can write to the system's temporary folder.
    init(app: URL, bundleID: String, caches: URL = .cachesDirectory) {
        (self.app, self.bundleID) = (app, bundleID)
        folder = caches.appending(path: bundleID).appending(path: "Update")
    }

    func clean() { try? FileManager.default.removeItem(at: folder) }

    /// Before anything is loaded.
    func canReplace() throws(UpdateFault) {
        let place = app.deletingLastPathComponent()
        if (try? place.resourceValues(forKeys: [.volumeIsReadOnlyKey]))?.volumeIsReadOnly == true { throw .notHere }
        guard access(place.path, W_OK) == 0, access(app.path, W_OK) == 0 else { throw .notAllowed }
    }

    // MARK: Loading

    /// The archive, which is exactly what GitHub describes.
    @concurrent func load(_ release: Release, with session: URLSession, progress: @Sendable (Double) async -> Void) async throws -> URL {
        clean()
        let archive = folder.appending(path: ReleaseSource.archiveName)
        let output: FileHandle
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
            try Data().write(to: archive)
            output = try FileHandle(forWritingTo: archive)
        } catch { throw UpdateFault.notInstalled }
        defer { try? output.close() }

        let bytes: URLSession.AsyncBytes
        do {
            let response: URLResponse
            (bytes, response) = try await session.bytes(from: release.archive)
            guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw UpdateFault.notDownloaded }
        } catch { throw Self.fault(error, .notDownloaded) }

        var hash = SHA256(), count = 0, part = Data(capacity: 1 << 16)
        func take() async throws {
            hash.update(data: part)
            do { try output.write(contentsOf: part) } catch { throw UpdateFault.notInstalled }
            part.removeAll(keepingCapacity: true)
            await progress(Double(count) / Double(release.size))
        }
        do {
            for try await byte in bytes {
                part.append(byte)
                count += 1
                if count > release.size { throw UpdateFault.refused }
                if part.count == 1 << 16 { try await take() }
            }
            try await take()
        } catch { throw Self.fault(error, .notDownloaded) }
        guard count == release.size, hash.finalize().map({ String(format: "%02x", $0) }).joined() == release.sha256 else {
            throw UpdateFault.refused
        }
        return archive
    }

    /// Calling it off is no fault.
    static func fault(_ error: any Error, _ otherwise: UpdateFault) -> any Error {
        if error is UpdateFault || error is CancellationError { return error }
        return (error as? URLError)?.code == .cancelled ? CancellationError() : otherwise
    }

    // MARK: Checking

    /// The new app out of the archive, ready to take the place of this one.
    @concurrent func unpack(_ archive: URL, of release: Release) async throws -> URL {
        let name = "\(Brand.name).app"
        // All of it belongs into the app, so nothing can land beside it. The one with "._" holds what macOS notes about the app itself.
        guard let list = Self.run("/usr/bin/zipinfo", ["-1", archive.path]), !list.isEmpty,
            list.split(separator: "\n").allSatisfy({ ($0.hasPrefix(name + "/") || $0 == "._" + name) && !$0.split(separator: "/").contains("..") }),
            let total = Self.run("/usr/bin/zipinfo", ["-t", archive.path])?.firstMatch(of: /([0-9]+) bytes uncompressed/),
            let size = Int(total.1), size <= Self.largestUnpacked
        else { throw UpdateFault.refused }
        let place = folder.appending(path: UUID().uuidString)
        guard Self.run("/usr/bin/ditto", ["-x", "-k", archive.path, place.path]) != nil else { throw UpdateFault.refused }
        try Task.checkCancellation()
        let new = place.appending(path: name)
        try check(new, version: release.version)
        return new
    }

    /// Really this app, in the version that was promised, whole, and made for this Mac. Who has signed it is not
    /// checked: a release has a Developer ID, and what developers build is signed ad hoc.
    func check(_ new: URL, version: String, macOS: OperatingSystemVersion = ProcessInfo.processInfo.operatingSystemVersion) throws(UpdateFault) {
        let kind = try? new.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
        guard kind?.isDirectory == true, kind?.isSymbolicLink == false,
            let info = NSDictionary(contentsOf: new.appending(path: "Contents/Info.plist")),
            info["CFBundleIdentifier"] as? String == bundleID, info["CFBundleVersion"] as? String == version, isIntact(new)
        else { throw .refused }
        let needed = info["LSMinimumSystemVersion"] as? String ?? "0"
        if Version.isNewer(needed, than: "\(macOS.majorVersion).\(macOS.minorVersion).\(macOS.patchVersion)") { throw .needsMacOS(needed) }
        guard Bundle(url: new)?.executableArchitectures?.contains(NSNumber(value: NSBundleExecutableArchitectureARM64)) == true else {
            throw .refused
        }
    }

    /// Every file is as it was when the app was signed, and it was signed under our name.
    private func isIntact(_ new: URL) -> Bool {
        var code: SecStaticCode?
        var requirement: SecRequirement?
        guard SecStaticCodeCreateWithPath(new as CFURL, [], &code) == errSecSuccess, let code,
            SecRequirementCreateWithString("identifier \"\(bundleID)\"" as CFString, [], &requirement) == errSecSuccess
        else { return false }
        let all = kSecCSCheckAllArchitectures | kSecCSCheckNestedCode | kSecCSStrictValidate | kSecCSRestrictSymlinks
        return SecStaticCodeCheckValidity(code, SecCSFlags(rawValue: all), requirement) == errSecSuccess
    }

    /// What it says, or nil when it fails.
    private static func run(_ tool: String, _ arguments: [String]) -> String? {
        let process = Process(), output = Pipe()
        process.executableURL = URL(filePath: tool)
        process.arguments = arguments
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        guard (try? process.run()) != nil, let said = try? output.fileHandleForReading.readToEnd() ?? Data() else { return nil }
        process.waitUntilExit()
        return process.terminationStatus == 0 ? String(decoding: said, as: UTF8.self) : nil
    }

    // MARK: Replacing

    /// Both apps change places in one step, so at any moment one of them is whole and in place. Returns where the earlier one is now.
    func replace(with new: URL) throws(UpdateFault) -> URL {
        if renamex_np(new.path, app.path, UInt32(RENAME_SWAP)) == 0 { return done(new) }
        guard errno == EXDEV else { throw .notInstalled }
        // The app is on another disk than the caches.
        let near = app.deletingLastPathComponent().appending(path: ".\(Brand.name)-\(UUID().uuidString).app")
        guard Self.run("/usr/bin/ditto", [new.path, near.path]) != nil, isIntact(near),
            renamex_np(near.path, app.path, UInt32(RENAME_SWAP)) == 0
        else {
            try? FileManager.default.removeItem(at: near)
            throw .notInstalled
        }
        return done(near)
    }

    private func done(_ old: URL) -> URL {
        // macOS remembers the version and the oldest macOS of the app that was here.
        LSRegisterURL(app as CFURL, true)
        return old
    }

    /// Opens the new app once this one has ended. When macOS does not open it, the earlier one comes back.
    func openAgain(old: URL) throws(UpdateFault) {
        let process = Process()
        process.executableURL = URL(filePath: "/bin/sh")
        process.arguments = ["-c", Self.afterwards, "sh", "\(getpid())", app.path, old.path]
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        do { try process.run() } catch { throw .notInstalled }
    }

    /// The paths are arguments and never part of the text.
    static let afterwards = """
        while /bin/kill -0 "$1" 2>/dev/null; do /bin/sleep 0.2; done
        if ! /usr/bin/open "$2"; then
          /bin/mv "$2" "$3.new" && { /bin/mv "$3" "$2" || /bin/mv "$3.new" "$2"; }
          /usr/bin/open "$2"
        fi
        /bin/rm -rf "$3" "$3.new"
        """
}
