import Foundation

/// The languages a Windows program can be shown. macOS has to know the name, or the engine follows the Mac.
struct LanguageChoice: Identifiable, Equatable {
    let id: String
    let name: String

    static let known = [
        "ar_SA", "bg_BG", "cs_CZ", "da_DK", "de_DE", "el_GR", "en_GB", "en_US", "es_ES", "es_MX", "fi_FI", "fr_CA", "fr_FR", "he_IL",
        "hr_HR", "hu_HU", "it_IT", "ja_JP", "ko_KR", "nb_NO", "nl_NL", "pl_PL", "pt_BR", "pt_PT", "ro_RO", "ru_RU", "sk_SK", "sv_SE",
        "tr_TR", "uk_UA", "zh_CN", "zh_TW",
    ]

    /// By name. A language set some other way is in the list as well, or the menu would show nothing.
    static func all(with current: String, locale: Locale = .current) -> [LanguageChoice] {
        let ids = current.isEmpty || known.contains(current) ? known : known + [current]
        return ids.map { LanguageChoice(id: $0, name: locale.localizedString(forIdentifier: $0) ?? $0) }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }
}
