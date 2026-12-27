import Foundation

enum Format {
    static func bytes(_ count: UInt64) -> String {
        // As the core writes them, whose words often stand beside ours. macOS would say "63 kB" in some countries.
        var size = 1000.0, unit = 0
        while Double(count) >= size * 999.5, unit + 1 < units.count { (size, unit) = (size * 1000, unit + 1) }
        let number = Double(count) / size
        let digits = number < 9.95 ? String(format: "%.1f", number).replacing(/\.0$/, with: "") : String(format: "%.0f", number)
        // A line never ends between the number and its unit.
        return "\(digits)\u{A0}\(units[unit])"
    }
    private static let units = ["KB", "MB", "GB", "TB"]

    /// macOS never ends a line before a full stop, not even that of ".exe". A zero-width space lets it.
    static func wrapping(_ text: String) -> String { text.replacingOccurrences(of: " .", with: " \u{200B}.") }

    /// `seconds` since 1970, as the core reports times: "Today", "Yesterday", a weekday or a date.
    static func day(_ seconds: UInt64, now: Date = .now, calendar: Calendar = .current) -> String {
        let date = Date(timeIntervalSince1970: TimeInterval(seconds))
        switch calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)).day ?? 0 {
        // A clock that was wrong for a while must not lead to an odd date.
        case ...0: return Strings.Common.today
        case 1: return Strings.Common.yesterday
        case 2...6: return date.formatted(style(calendar).weekday(.wide))
        default:
            let style = style(calendar).month(.abbreviated).day()
            return date.formatted(calendar.isDate(date, equalTo: now, toGranularity: .year) ? style : style.year())
        }
    }

    /// The same inside a sentence.
    static func dayInSentence(_ seconds: UInt64, now: Date) -> String {
        let day = day(seconds, now: now)
        return [Strings.Common.today, Strings.Common.yesterday].contains(day) ? day.lowercased() : "on \(day)"
    }

    /// "December 20 at 9:41 AM", to tell apart what was made on the same day.
    static func dayAndTime(_ seconds: UInt64, calendar: Calendar = .current) -> String {
        let date = Date(timeIntervalSince1970: TimeInterval(seconds))
        let day = date.formatted(style(calendar).month(.wide).day())
        return "\(day) at \(date.formatted(style(calendar).hour().minute()))"
    }

    private static func style(_ calendar: Calendar) -> Date.FormatStyle { Date.FormatStyle(calendar: calendar, timeZone: calendar.timeZone) }

    /// "The Complete a… Edition", for a button.
    static func shortened(_ name: String, to limit: Int) -> String {
        guard name.count > limit else { return name }
        return "\(name.prefix(limit / 2).trimmingCharacters(in: .whitespaces))…\(name.suffix(limit - limit / 2 - 1).trimmingCharacters(in: .whitespaces))"
    }

    /// For a report that somebody else reads.
    static func withoutNames(_ text: String) -> String {
        let secrets = [(NSHomeDirectory(), "~"), (NSUserName(), "user"), (NSFullUserName(), "user")]
        return secrets.reduce(text) { $1.0.isEmpty ? $0 : $0.replacingOccurrences(of: $1.0, with: $1.1) }
    }

    static func fileName(_ path: String) -> String { URL(filePath: path).lastPathComponent }
    static func folder(of path: String) -> String { URL(filePath: path).deletingLastPathComponent().path }
}
