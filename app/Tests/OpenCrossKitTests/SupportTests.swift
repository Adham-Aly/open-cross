import CoreBindings
import Foundation
import Synchronization
import Testing

@testable import OpenCrossKit

@Suite struct TheLiveCore {
    /// Answers `library` at once and `runCommand` only when told to.
    private final class SlowApi: CoreApi, @unchecked Sendable {
        let release = DispatchSemaphore(value: 0)
        override func library() throws -> Library { Demo.library() }
        override func runCommand(program: String, command: String) throws -> String {
            release.wait()
            return "done"
        }
    }

    @Test(.timeLimit(.minutes(30))) func aLongCallHoldsUpNothing() async throws {
        let api = SlowApi(noHandle: CoreApi.NoHandle())
        let core = LiveCore(connect: { _ in api })
        async let output = core.runCommand(program: "p", command: "c")
        for _ in 0..<20 { #expect(try await core.library().programs.count == 8) }
        api.release.signal()
        #expect(try await output == "done")
    }

    @Test func eventsKeepTheirOrder() async throws {
        let sink = Mutex<(any EventSink)?>(nil)
        let core = LiveCore(connect: { new in
            sink.withLock { $0 = new }
            return SlowApi(noHandle: CoreApi.NoHandle())
        })
        _ = try await core.library()
        for number in 0..<100 { sink.withLock(\.self)?.onEvent(event: .problem(program: "\(number)", message: Demo.downloadFailed)) }
        var number = 0
        for await event in core.events {
            #expect(event == .problem(program: "\(number)", message: Demo.downloadFailed))
            number += 1
            if number == 100 { break }
        }
    }

    @Test func aFailedConnectionIsTriedAgain() async throws {
        let attempts = Mutex(0)
        let core = LiveCore(connect: { _ in
            let attempt = attempts.withLock {
                $0 += 1
                return $0
            }
            if attempt == 1 { throw CoreError.Failed(message: Demo.downloadFailed) }
            return SlowApi(noHandle: CoreApi.NoHandle())
        })
        try await core.close()
        #expect(attempts.withLock(\.self) == 0, "closing must not create a core")
        await #expect(throws: CoreError.self) { try await core.library() }
        _ = try await core.library()
        _ = try await core.library()
        #expect(attempts.withLock(\.self) == 2)
    }
}

@Suite struct Words {
    @Test func messagesOfUnknownErrors() {
        struct Odd: Error {}
        #expect(UiMessage(CoreError.Failed(message: Demo.downloadFailed)) == Demo.downloadFailed)
        #expect(UiMessage(Odd()).code == "internal")
        #expect(UiMessage(Odd()).actions == [.dismiss])
    }

    @Test func aLineCanEndBeforeTheNameOfAnEnding() {
        #expect(Format.wrapping("They end in .exe or .msi. Others do not.") == "They end in \u{200B}.exe or \u{200B}.msi. Others do not.")
    }

    @Test func anAddressAtTheEndOfANoticeIsALink() {
        let linked = Notice("Only the maker’s test version works here. https://example.com/a-b")
        #expect(linked.words == "Only the maker’s test version works here.")
        #expect(linked.page?.absoluteString == "https://example.com/a-b")
        for text in ["Nothing to click here.", "See https://example.com for more."] {
            #expect(Notice(text).words == text)
            #expect(Notice(text).page == nil)
        }
    }

    @Test func bytesAndDays() throws {
        for (count, words) in [
            (0, "0 KB"), (63_000, "63 KB"), (1_600_000, "1.6 MB"), (2_000_000, "2 MB"), (999_700, "1 MB"), (294_848_608, "295 MB"), (2_490_000_000, "2.5 GB"),
        ] as [(UInt64, String)] {
            #expect(Format.bytes(count) == words.replacing(" ", with: "\u{A0}"), "as the core writes it")
        }
        #expect(Format.bytes(.max).isEmpty == false)
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(identifier: "UTC"))
        let now = Date(timeIntervalSince1970: 1_798_156_800)
        #expect(Format.day(1_798_156_800 - 60, now: now, calendar: calendar) == Strings.Common.yesterday)
        #expect(Format.day(1_798_156_800 + 60, now: now, calendar: calendar) == Strings.Common.today)
        #expect(Format.day(1_798_156_800 + 200_000, now: now, calendar: calendar) == Strings.Common.today, "the clock was wrong")
        func day(_ days: UInt64) -> String { Format.day(1_798_156_800 - days * 86_400, now: now, calendar: calendar) }
        // The 25th of December 2026 is a Friday.
        var words = Date.FormatStyle(calendar: calendar, timeZone: calendar.timeZone)
        #expect(day(2) == now.addingTimeInterval(-2 * 86_400).formatted(words.weekday(.wide)))
        #expect(day(6) == now.addingTimeInterval(-6 * 86_400).formatted(words.weekday(.wide)))
        words = words.month(.abbreviated).day()
        #expect(day(7) == now.addingTimeInterval(-7 * 86_400).formatted(words), "a weekday would be that of this week")
        #expect(!day(7).contains("2026"))
        #expect(Format.day(1_700_000_000, now: now, calendar: calendar).contains("2023"))
    }
}

@Suite struct CommandLineOptions {
    @Test func everyStateOfThePlanExists() {
        let names = DemoState.all.map(\.name)
        #expect(
            Set(names).isSuperset(of: [
                "welcome", "welcome-no-download", "setup-progress", "setup-failed", "empty", "empty-drop", "library", "library-running",
                "library-steam-3", "library-steam-12", "library-steam-open", "library-steam-empty", "library-programs", "library-icons",
                "library-names", "library-many", "library-one", "library-unfocused", "library-drop", "library-drop-card", "library-job",
                "search", "search-none", "jobs", "removal", "removal-running", "removal-unfinished", "removal-done", "leaving",
                "add-install", "add-open", "add-blocked", "job-failed", "choose", "access", "inspector", "empty-drop-refused", "library-work",
                "inspector-missing", "belongs", "password", "components", "what-to-add",
                "inspector-fixing", "inspector-additions", "inspector-not-responding", "help-graphics", "start-file", "choose-many", "setup-files",
                "library-note", "inspector-more", "inspector-problem", "fix", "fix-none", "delete", "delete-steam", "delete-documents", "saves-back", "undo",
                "advanced", "command", "settings", "help", "new-version", "new-version-start", "new-version-details",
            ]))
        #expect(Set(names).count == names.count)
    }

    @Test func reading() throws {
        #expect(try LaunchOptions(arguments: []) == LaunchOptions())
        #expect(try LaunchOptions(arguments: ["-NSDocumentRevisionsDebugMode", "YES"]) == LaunchOptions())
        let options = try LaunchOptions(arguments: [
            "--demo", "library", "--appearance", "dark", "--contrast", "increased", "--text-size", "largest", "--size", "560x420",
            "--snapshot", "/tmp/a.png", "--framed",
        ])
        #expect(options.demo == "library")
        #expect(options.appearance == .dark)
        #expect(options.increasedContrast)
        #expect(options.textSize == .largest)
        #expect(options.size == CGSize(width: 560, height: 420))
        #expect(options.snapshot == "/tmp/a.png" && options.isFramed)
    }

    @Test(arguments: [
        ["--demo"], ["--demo", "nowhere"], ["--snapshot", "a.png"], ["--demo", "library", "--size", "560"],
        ["--demo", "library", "--size", "1x1"], ["--demo", "library", "--appearance", "blue"], ["--other"],
    ])
    func refusing(arguments: [String]) {
        #expect(throws: LaunchOptions.Invalid.self) { try LaunchOptions(arguments: arguments) }
    }
}
