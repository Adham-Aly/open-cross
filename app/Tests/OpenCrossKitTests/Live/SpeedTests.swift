import AppKit
import CoreBindings
import Foundation
import Testing

@testable import OpenCrossKit

/// Times and memory of the model and the views on the real core. They need the process, and better the Mac, for themselves:
/// tools/e2e/app/measure.sh runs them and shows the numbers.
@MainActor @Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["OC_MEASURE"] != nil, "run by tools/e2e/app/measure.sh"))
struct Speed {
    /// Up to a tenth of a second between a press and its answer feels immediate.
    private static let action = Duration.milliseconds(100)
    /// Changes that come by themselves, and scrolling, must not cost a frame: somebody may be moving something just then.
    private static let frame = Duration.milliseconds(16)

    @Test func nothingHoldsUpTheMainThread() async throws {
        try await Live.run(engine: false) { live in
            let model = live.model
            let interface = Interface(model, isHeard: false)
            let watch = MainThreadWatch()
            @MainActor func step(_ name: String, _ work: @MainActor () async throws -> Void) async throws {
                watch.begin(name)
                try await work()
                // What follows from it belongs to it, such as sizes, events and movement.
                for _ in 0..<30 { try await interface.nextFrame() }
            }
            @MainActor func until(_ condition: () -> Bool) async throws {
                let end = ContinuousClock.now + generousTime
                while !condition(), ContinuousClock.now < end { try await interface.nextFrame() }
                #expect(condition(), "\(model.library)")
            }
            try await step("window") {}
            try await step("setup") {
                await model.setUpEngine()
                try await until { model.screen == .empty }
            }
            for round in ["first", "second", "third"] {
                try await step("\(round) drop") {
                    let file = "\(round) Setup.exe"
                    try await interface.drop(try live.home.program(file, .installs([round: .runsUntilStopped], after: 300)))
                    try await until { model.sheet != nil }
                }
                try await step("\(round) install") {
                    guard case .add(let offer)? = model.sheet else { return }
                    await model.accept(offer, bottle: nil, showInstaller: true)
                    try await until { model.runningJobs.isEmpty && model.selectedProgram != nil }
                }
                let program = try #require(model.selectedProgram)
                try await step("\(round) details") { model.showsDetails = true }
                if let other = model.library.programs.first(where: { $0.id != program.id }) {
                    try await step("\(round) selecting another") { model.selection = other.id }
                    try await step("\(round) selecting it again") { model.selection = program.id }
                }
                try await step("\(round) hiding them") { model.showsDetails = false }
                try await step("\(round) open") {
                    await model.open(program)
                    try await until { model.selectedProgram?.lastOpened != nil }
                }
                try await step("\(round) stop") { await model.stop(program) }
                // The library stays on the screen for the others.
                if round == "first" { continue }
                try await step("\(round) remove") {
                    await model.askToDelete(program)
                    try await until { interface.isShowingSheet }
                    await model.delete(program)
                }
            }
            watch.report { _ in Self.action }
        }
    }

    @Test func aHundredPrograms() async throws {
        let home = try LiveHome()
        defer { home.end() }
        try home.fill(100)
        let clock = ContinuousClock()
        do {
            let first = Live(home)
            print("MEASURE start that builds 100 Mac apps: \(await clock.measure { await first.model.start() })")
            await first.model.setUpEngine()
            try await first.until("the engine is there") { first.model.library.isEngineReady }
            await first.model.close()
        }
        try await home.isFree()
        let live = Live(home)
        let start = await clock.measure { await live.model.start() }
        print("MEASURE start with 100 programs: \(start)")
        #expect(live.model.library.programs.count == 100)

        var times: [Duration] = []
        for _ in 0..<50 { times.append(try await clock.measure { _ = try await live.core.library() }) }
        times.sort()
        print("MEASURE library() with 100 programs: median \(times[25]), worst \(times[49])")
        #expect(times[49] < .milliseconds(50))

        let interface = Interface(live.model, isHeard: false)
        let watch = MainThreadWatch()
        watch.begin("first page, with 100 programs")
        for _ in 0..<30 { try await interface.nextFrame() }
        for number in 1...10 {
            watch.begin("rename \(number)")
            await live.model.rename(try #require(live.model.library.programs.first { $0.name == "Program \(number)" }), to: "Other \(number)")
            for _ in 0..<15 { try await interface.nextFrame() }
        }
        for way in ["down", "up"] {
            watch.begin("scrolling \(way) through 100 cards")
            // As fast as a finger on a trackpad.
            for _ in 0..<120 {
                try interface.scroll(by: way == "down" ? 60 : -60)
                try await interface.nextFrame()
            }
        }
        watch.begin("selecting")
        for program in live.model.library.programs.prefix(20) {
            live.model.selection = program.id
            try await interface.nextFrame()
        }
        watch.report { $0.hasPrefix("rename") || $0.hasPrefix("scrolling") ? Self.frame : Self.action }

        // The first ones fill caches.
        for _ in 0..<50 { await live.model.refresh() }
        let before = footprint()
        for _ in 0..<200 { await live.model.refresh() }
        let growth = footprint() - before
        print("MEASURE memory: \(before / 1024) KB, after 200 refreshes \(growth / 1024) KB more")
        #expect(growth < 2 << 20)
        await live.model.close()
    }

    private func footprint() -> Int {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        let result = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        #expect(result == KERN_SUCCESS)
        return Int(info.phys_footprint)
    }
}

/// Measures every turn of the main run loop: how long events, clicks and drawing would have to wait.
@MainActor private final class MainThreadWatch {
    private struct Step {
        let name: String
        /// With all that kept it waiting, the rest of the Mac included.
        var longest = Duration.zero
        var working = Duration.zero
        var turns = 0
    }

    private var steps: [Step] = []
    private var began: (time: ContinuousClock.Instant, worked: UInt64)?
    private var observer: CFRunLoopObserver?

    init() {
        let activities: CFRunLoopActivity = [.afterWaiting, .beforeWaiting]
        observer = CFRunLoopObserverCreateWithHandler(nil, activities.rawValue, true, 0) { [unowned self] _, activity in
            MainActor.assumeIsolated { activity == .afterWaiting ? self.begin() : self.end() }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }
    isolated deinit { CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes) }

    func begin(_ name: String) { steps.append(Step(name: name)) }

    private func begin() { began = (.now, clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) }

    private func end() {
        guard let began, !steps.isEmpty else { return }
        let took = began.time.duration(to: .now)
        let worked = Duration.nanoseconds(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - began.worked)
        steps[steps.count - 1].turns += 1
        steps[steps.count - 1].longest = max(took, steps[steps.count - 1].longest)
        steps[steps.count - 1].working = max(worked, steps[steps.count - 1].working)
    }

    func report(limit: (String) -> Duration) {
        for step in steps {
            print("MEASURE \(step.name): longest turn \(step.longest), most work in one \(step.working), \(step.turns) turns")
            #expect(step.working < limit(step.name), "\(step.name)")
        }
    }
}
