import AppKit

/// What VoiceOver would find in a window. A control without words is a fault.
@MainActor struct AccessibilityTree {
    struct Element {
        let depth: Int
        let role: NSAccessibility.Role
        let words: String
        let isEnabled: Bool
        /// What answers for it. SwiftUI's own do not declare the protocol.
        let object: AnyObject
    }

    private(set) var elements: [Element] = []
    /// Some system controls name an ancestor as their child.
    private var seen: Set<ObjectIdentifier> = []
    /// Keeps them alive, so that no two share an identity.
    private var visited: [AnyObject] = []

    /// What a person can use, or would otherwise not know about.
    private static let needsWords: Set<NSAccessibility.Role> = [
        .button, .checkBox, .radioButton, .popUpButton, .menuButton, .textField, .textArea, .slider, .link, .image, .table,
        .outline, .comboBox, .progressIndicator, NSAccessibility.Role(rawValue: "AXSwitch"),
    ]

    /// SwiftUI builds its tree only for a process that something is listening to, which this announces.
    static func prepare() {
        NSApplication.shared.perform(
            NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: NSNumber(true), with: "AXEnhancedUserInterface")
    }

    /// Reads the content and the toolbar. The rest of the title bar is the system's.
    init(_ window: NSWindow) {
        if let content = window.contentView { visit(content, depth: 0) }
        for item in window.toolbar?.items ?? [] {
            if let view = item.view { visit(view, depth: 0) }
        }
    }

    private mutating func visit(_ object: Any, depth: Int) {
        let element = object as AnyObject
        guard seen.insert(ObjectIdentifier(element)).inserted else { return }
        visited.append(element)
        guard let role = element.accessibilityRole?() ?? nil, role != .scrollBar else { return }
        let isShown = element.isAccessibilityElement?() == true
        if isShown {
            elements.append(
                Element(
                    depth: depth, role: role, words: Self.words(of: element), isEnabled: element.isAccessibilityEnabled?() ?? true,
                    object: element))
        }
        for child in (element.accessibilityChildren?() ?? nil) ?? [] { visit(child, depth: isShown ? depth + 1 : depth) }
    }

    private static func words(of element: AnyObject) -> String {
        let title = (element.accessibilityTitleUIElement?() ?? nil) as AnyObject?
        return [
            text("accessibilityLabel", of: element), text("accessibilityTitle", of: element),
            title.flatMap { text("accessibilityValue", of: $0) }, text("accessibilityValue", of: element),
        ].compactMap(\.self).first { !$0.isEmpty } ?? ""
    }

    /// By name, because the declared types do not hold: some elements answer with attributed text or a number.
    static func text(_ attribute: String, of element: AnyObject) -> String? {
        let selector = NSSelectorFromString(attribute)
        guard element.responds(to: selector), let value = element.perform(selector)?.takeUnretainedValue() else { return nil }
        return value as? String ?? (value as? NSAttributedString)?.string
    }

    /// Prints the tree and fails if a control says nothing.
    func check() throws {
        for element in elements {
            let state = element.isEnabled || !Self.needsWords.contains(element.role) ? "" : " (off)"
            print("\(String(repeating: "  ", count: element.depth))\(element.role.rawValue) “\(element.words)”\(state)")
        }
        guard elements.count > 1 else { throw OffscreenRun.Failed(description: "no accessibility elements found") }
        let silent = elements.filter { Self.needsWords.contains($0.role) && $0.words.isEmpty }
        if !silent.isEmpty {
            throw OffscreenRun.Failed(description: "without a label: \(silent.map(\.role.rawValue).joined(separator: ", "))")
        }
    }
}
