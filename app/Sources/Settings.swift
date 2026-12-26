import Foundation

/// Preferences, stored in the input method's own defaults domain (`org.kanmli.inputmethod.Kanmli`).
/// Tests point `store` at a scratch suite.
enum Settings {
    static var store: UserDefaults = .standard
    private static var d: UserDefaults { store }

    enum DigitRow: String {
        /// On a layout whose digit row gives symbols without Shift (French AZERTY), the keys of
        /// 2 3 5 6 7 8 9 give digits while Kanmli is on; see `Composer.digitRow`.
        case automatic
        /// Keys give whatever the letters layout gives.
        case off
    }

    /// Which Latin layout gives the letters (Kanmli translates keys itself, see `KeyLayout`).
    enum Letters: String {
        /// The last Latin keyboard selected before Kanmli (French-PC, US…).
        case follow
        case french
        case us
    }

    enum Theme: String { case light, dark }

    /// The dialect of the suggestions. Default: Darija.
    static var dialect: Dialect {
        get { Dialect(key: d.string(forKey: "dialect") ?? "") ?? .darija }
        set { d.set(newValue.key, forKey: "dialect") }
    }

    /// The dialect used before the current one: ⌃⇧D switches between the two. Default: standard Arabic.
    static var previousDialect: Dialect {
        get {
            let p = Dialect(key: d.string(forKey: "previousDialect") ?? "") ?? .standard
            return p != dialect ? p : (dialect == .darija ? .standard : .darija)
        }
        set { d.set(newValue.key, forKey: "previousDialect") }
    }

    /// Choose a dialect; the one it replaces becomes the other end of ⌃⇧D.
    static func choose(_ new: Dialect) {
        let current = dialect
        guard new != current else { return }
        previousDialect = current
        dialect = new
    }

    static var learning: Bool {
        get { d.object(forKey: "learning") as? Bool ?? true }
        set { d.set(newValue, forKey: "learning") }
    }

    static var digitRow: DigitRow {
        get { DigitRow(rawValue: d.string(forKey: "digitRow") ?? "") ?? .automatic }
        set { d.set(newValue.rawValue, forKey: "digitRow") }
    }

    /// Default: French when a French layout is enabled on this Mac, else follow the last Latin keyboard.
    static var letters: Letters {
        get {
            if let s = d.string(forKey: "letters"), let l = Letters(rawValue: s) { return l }
            return KeyLayout.enabledLatinLayouts().contains(where: KeyLayout.isFrench) ? .french : .follow
        }
        set { d.set(newValue.rawValue, forKey: "letters") }
    }

    /// The last Latin keyboard layout selected outside Kanmli (kept up to date by `main.swift`).
    static var lastLatinLayout: String? {
        get { d.string(forKey: "lastLatinLayout") }
        set { d.set(newValue, forKey: "lastLatinLayout") }
    }

    /// The layout ID the letters come from now. Always a Latin (ASCII-capable) layout.
    static func lettersLayoutID() -> String {
        let enabled = KeyLayout.enabledLatinLayouts()
        switch letters {
        case .french:
            if let last = lastLatinLayout, KeyLayout.isFrench(last) { return last }
            return enabled.first(where: KeyLayout.isFrench) ?? KeyLayout.frenchPC
        case .us:
            return KeyLayout.us
        case .follow:
            return lastLatinLayout ?? KeyLayout.currentLatinLayout() ?? enabled.first ?? KeyLayout.us
        }
    }

    /// Light unless the user picks dark in the menu (not taken from the system appearance).
    static var theme: Theme {
        get { Theme(rawValue: d.string(forKey: "theme") ?? "") ?? .light }
        set { d.set(newValue.rawValue, forKey: "theme") }
    }

    /// `defaults write org.kanmli.inputmethod.Kanmli debug -bool true`: log events to
    /// ~/Library/Logs/Kanmli.log. Note: virtual key codes + modifiers can reconstruct typed text;
    /// keep off except while troubleshooting, and remove with `scripts/uninstall.sh --purge`.
    static var debug: Bool { d.bool(forKey: "debug") }
    private static let maxLogBytes: off_t = 1_048_576

    static func log(_ msg: @autoclosure () -> String) {
        guard debug else { return }
        let logsDir = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Logs", isDirectory: true)
        try? FileManager.default.createDirectory(at: logsDir, withIntermediateDirectories: true)
        let url = logsDir.appendingPathComponent("Kanmli.log")
        let line = "\(Date()) \(msg())\n"
        guard let data = line.data(using: .utf8) else { return }
        var st = stat()
        if lstat(url.path, &st) == 0 && (st.st_mode & S_IFMT) == S_IFREG && st.st_size > maxLogBytes {
            let prev = logsDir.appendingPathComponent("Kanmli.log.1")
            try? FileManager.default.removeItem(at: prev)
            try? FileManager.default.moveItem(at: url, to: prev)
        }
        let fd = open(url.path, O_WRONLY | O_CREAT | O_APPEND | O_NOFOLLOW, 0o600)
        guard fd >= 0 else { return }
        defer { close(fd) }
        data.withUnsafeBytes { raw in
            guard let ptr = raw.baseAddress else { return }
            _ = write(fd, ptr, raw.count)
        }
    }

    /// Arabic candidates shown before the list is expanded.
    static let collapsedCount = 5
}
