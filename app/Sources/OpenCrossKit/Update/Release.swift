import Foundation

/// A version of the app that GitHub offers.
struct Release: Equatable, Sendable {
    let version: String
    /// What is new, in Markdown.
    let notes: String
    let archive: URL
    let size: Int
    let sha256: String
}

/// Where new versions come from: one repository on GitHub, from Info.plist.
struct ReleaseSource: Sendable {
    /// What GitHub tells about the newest release.
    let latest: URL
    /// Every file is below this address.
    let downloads: URL

    init?(info: [String: Any]?) {
        guard let latest = (info?["OCLatestRelease"] as? String).flatMap(URL.init(string:)),
            let downloads = (info?["OCReleaseDownloads"] as? String).flatMap(URL.init(string:))
        else { return nil }
        (self.latest, self.downloads) = (latest, downloads)
    }

    static let archiveName = "\(Brand.name).zip"
    private static let largest = 1 << 30

    private struct Answer: Decodable {
        struct Asset: Decodable {
            let name: String
            let size: Int
            let digest: String?
        }
        let tag_name: String
        let body: String?
        let assets: [Asset]
    }

    /// The address is put together here, so that no answer can lead to another place.
    func release(from data: Data) throws(UpdateFault) -> Release {
        guard let answer = try? JSONDecoder().decode(Answer.self, from: data),
            let tag = answer.tag_name.wholeMatch(of: /v([0-9]{1,9}(?:\.[0-9]{1,9}){1,3})/),
            let asset = answer.assets.first(where: { $0.name == Self.archiveName }), (1...Self.largest).contains(asset.size),
            let sum = asset.digest?.wholeMatch(of: /sha256:([0-9a-f]{64})/)
        else { throw .unclear }
        return Release(
            version: String(tag.1), notes: answer.body ?? "", archive: downloads.appending(path: answer.tag_name).appending(path: asset.name),
            size: asset.size, sha256: String(sum.1))
    }
}

/// "0.10" is newer than "0.9.1", and "1.0" is as new as "1".
enum Version {
    static func isNewer(_ version: String, than other: String) -> Bool {
        let (one, two) = (numbers(version), numbers(other))
        for place in 0..<max(one.count, two.count) {
            let (left, right) = (place < one.count ? one[place] : 0, place < two.count ? two[place] : 0)
            if left != right { return left > right }
        }
        return false
    }

    private static func numbers(_ version: String) -> [Int] { version.split(separator: ".").map { Int($0) ?? 0 } }
}

/// Why there is no update.
enum UpdateFault: Error, Equatable {
    case notLooked, notDownloaded
    /// GitHub's answer has no version in it that could be installed.
    case unclear
    /// Not what GitHub describes, or not an intact copy of this app.
    case refused
    /// The new version needs this macOS.
    case needsMacOS(String)
    /// The app is on a disk image, or macOS runs it from a hidden place.
    case notHere
    /// This account may not change the folder of the app.
    case notAllowed
    case notInstalled

    var title: String {
        switch self {
        case .notLooked, .unclear: Strings.Update.notLooked
        case .notDownloaded: Strings.Update.notDownloaded
        case .refused: Strings.Update.refused
        case .needsMacOS(let version): Strings.Update.needsTitle(version)
        case .notHere: Strings.Shell.moveTitle
        case .notAllowed, .notInstalled: Strings.Update.notInstalled
        }
    }

    var detail: String {
        switch self {
        case .notLooked, .notDownloaded: Strings.Update.connection
        case .unclear: Strings.Update.unclear
        case .refused: Strings.Update.notOurs
        case .needsMacOS: Strings.Update.needsDetail
        case .notHere: Strings.Update.moveDetail
        case .notAllowed: Strings.Update.notAllowed
        case .notInstalled: Strings.Update.nothingChanged
        }
    }

    var canTryAgain: Bool {
        switch self {
        case .notLooked, .notDownloaded, .unclear, .refused, .notInstalled: true
        case .needsMacOS, .notHere, .notAllowed: false
        }
    }
}
