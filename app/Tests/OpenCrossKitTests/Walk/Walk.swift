import AppKit
import CoreBindings
import CoreTesting
import SwiftUI
import Testing

@testable import OpenCrossKit

/// Not a test: the real interface on the real core and engine, used by commands from a file as a person would use it, in a
/// window nobody sees. tools/e2e/app/walk.sh starts it and hands it the commands.
@MainActor @Suite(.enabled(if: ProcessInfo.processInfo.environment["OC_WALK"] != nil, "run by tools/e2e/app/walk.sh")) struct Walk {
    @Test func throughTheApp() async throws {
        let places = ProcessInfo.processInfo.environment
        // AppKit stops the innermost run loop now and then, as after a double click. The one of the tests would end the process.
        var isWalking = true
        defer { isWalking = false }
        RunLoop.main.perform { MainActor.assumeIsolated { while isWalking { NSApplication.shared.run() } } }
        let mail = URL(filePath: try #require(places["OC_WALK"]))
        let desktop = WalkDesktop()
        let connect: @Sendable (any EventSink) throws -> any CoreApiProtocol
        var toDrop: [String] = []
        var home: LiveHome?
        if let programs = places["OC_WALK_PROGRAMS"] {
            // It refuses to work without OPENCROSS_HOME, so that nobody's own programs are ever touched.
            connect = { sink in
                var core: UInt64 = 0
                try TestingError.check(opencross_testing_real_core(programs, FfiConverterTypeEventSink_lower(sink), &core))
                return CoreApi(unsafeFromHandle: core)
            }
        } else {
            let own = try LiveHome()
            home = own
            try toDrop = [
                own.program("Paint Setup.exe", .installs(["Paint": .runsUntilStopped, "Editor": .runsUntilStopped], after: 1500)),
                own.program("Moonbase/Moonbase.exe", .runsUntilStopped),
                own.program("Odd Setup.exe", Behaviour(exit: 1603)),
            ]
            connect = { try own.connect($0) }
        }
        func open() async -> Walker {
            let model = AppModel(core: LiveCore(connect: connect), desktop: desktop)
            let updates = places["OC_WALK_NEWER"].map {
                Demo.updates(of: model, to: Release(version: $0, notes: Demo.release.notes, archive: URL(filePath: "/"), size: 1, sha256: ""), isKnown: false)
            }
            let walker = Walker(model, updates: updates, desktop: desktop, pictures: mail)
            model.isInFront = true
            await model.start()
            updates?.start()
            return walker
        }
        var walker: Walker? = await open()

        let command = mail.appending(path: "command"), answer = mail.appending(path: "answer")
        try Data(toDrop.map { "to drop: \($0)\n" }.joined().utf8).write(to: mail.appending(path: "ready"))
        while true {
            guard let line = try? String(contentsOf: command, encoding: .utf8) else {
                await walker?.turn()
                continue
            }
            try FileManager.default.removeItem(at: command)
            let words = line.trimmingCharacters(in: .whitespacesAndNewlines)
            let said: String
            do {
                if words.hasPrefix("restart") {
                    // The core goes with the last one that knows it.
                    await walker?.end()
                    walker = nil
                    try await home?.isFree()
                    let version = words.dropFirst(7).trimmingCharacters(in: .whitespaces)
                    // What crates/oc-proc/src/mac.rs takes for this Mac, in builds for tests only.
                    if !version.isEmpty { setenv("OPENCROSS_TEST_MAC", "\(version) arm64 yes", 1) }
                    walker = await open()
                    said = "ok"
                } else {
                    said = words == "stop" ? "stopped" : try await walker?.obey(words) ?? "FAILED: the app did not open again"
                }
            } catch {
                said = "FAILED: \(error)"
            }
            if words == "stop" {
                await walker?.end()
                home?.end()
            }
            try Data((said + "\n").utf8).write(to: answer, options: .atomic)
            if words == "stop" { return }
        }
    }
}
