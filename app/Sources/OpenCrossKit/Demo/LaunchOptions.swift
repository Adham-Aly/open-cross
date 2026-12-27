import CoreGraphics
import Foundation
import SwiftUI

/// The command line, which exists for demo mode only. The app itself takes no arguments.
struct LaunchOptions: Equatable {
    enum Appearance: String { case light, dark }
    enum TextSize: String { case `default`, largest }
    struct Invalid: Error, Equatable { let reason: String }

    var demo: String?
    var appearance: Appearance?
    var increasedContrast = false
    var textSize = TextSize.default
    var size: CGSize?
    var snapshot: String?
    /// With round corners and a shadow, as pictures in documents show a window.
    var isFramed = false
    var accessibility = false

    static let usage = """
        usage: OpenCross --demo <state> [--appearance light|dark] [--contrast increased] [--text-size default|largest]
                         [--size WxH] [--snapshot <file.png> [--framed] | --accessibility]
        states: \(DemoState.all.map(\.name).joined(separator: " "))
        """

    init() {}

    init(arguments: [String]) throws {
        var rest = arguments[...]
        func value(_ option: String) throws -> String {
            guard let value = rest.popFirst() else { throw Invalid(reason: "\(option) needs a value") }
            return value
        }
        func choice<T>(_ option: String, _ make: (String) -> T?) throws -> T {
            let text = try value(option)
            guard let result = make(text) else { throw Invalid(reason: "\(option) does not accept \(text)") }
            return result
        }
        while let argument = rest.popFirst() {
            switch argument {
            case "--demo": demo = try choice(argument) { DemoState.named($0)?.name }
            case "--appearance": appearance = try choice(argument, Appearance.init)
            case "--contrast": increasedContrast = try choice(argument) { $0 == "increased" ? true : $0 == "default" ? false : nil }
            case "--text-size": textSize = try choice(argument, TextSize.init)
            case "--size": size = try choice(argument, Self.size)
            case "--snapshot": snapshot = try value(argument)
            case "--framed": isFramed = true
            case "--accessibility": accessibility = true
            // The system passes such settings to a program started from Finder or a debugger.
            case let option where option.hasPrefix("-NS") || option.hasPrefix("-Apple"): _ = rest.popFirst()
            default: throw Invalid(reason: "unknown option \(argument)")
            }
        }
        if demo == nil, self != LaunchOptions() { throw Invalid(reason: "--demo is missing") }
    }

    private static func size(_ text: String) -> CGSize? {
        let sides = text.split(separator: "x").compactMap { Int($0) }
        guard sides.count == 2, sides.allSatisfy({ (100...4000).contains($0) }) else { return nil }
        return CGSize(width: sides[0], height: sides[1])
    }
}
