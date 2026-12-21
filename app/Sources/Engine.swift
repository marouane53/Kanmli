import Foundation
import KanmliCore

/// The candidate list for the word being typed (JSON from `core/src/lib.rs`).
struct CandidateList: Decodable {
    struct Item: Decodable {
        let t: String
        let k: String
        var isRawLatin: Bool { k == "RawLatin" }
    }
    var raw: String = ""
    var key: String = ""
    /// The engine's dialect code (in Automatic: the dialect guessed so far).
    var dialect: String = "MAG"
    var accepted: Bool = true
    var sel: Int = 0
    var items: [Item] = []

    var isEmpty: Bool { items.isEmpty }
    /// Arabic (and number) candidates; the raw-Latin item is always last and kept apart.
    var choices: [Item] { items.filter { !$0.isRawLatin } }
}

struct CommitResult: Decodable {
    var t: String = ""
    var space: Bool = false
    var latin: String = ""
    /// The engine's key for the Latin (what learning is filed under).
    var key: String = ""
    /// A plain Space on the top word: a weak vote, cancelled if the word is corrected right after.
    var weak: Bool = false
    var rank: Int = 0
    var arabic: Bool = false
    var kind: String = ""
}

/// The dialect the suggestions are for (`KANMLI_*` in core/include/kanmli.h). The raw values of
/// Darija and standard Arabic are those the settings of version 0.3 stored.
enum Dialect: UInt32, CaseIterable {
    case darija = 0, standard = 1, automatic = 2, egyptian = 3, levantine = 4, gulf = 5, iraqi = 6

    /// The order of the menu.
    static let menuOrder: [Dialect] = [.darija, .standard, .egyptian, .levantine, .gulf, .iraqi, .automatic]

    /// Tuned and measured by Kanmli; the others use the engine's model without dialect-specific tuning.
    var isTuned: Bool { self == .darija || self == .standard }

    /// Stored in the settings.
    var key: String {
        switch self {
        case .darija: return "darija"
        case .standard: return "standard"
        case .automatic: return "automatic"
        case .egyptian: return "egyptian"
        case .levantine: return "levantine"
        case .gulf: return "gulf"
        case .iraqi: return "iraqi"
        }
    }

    init?(key: String) {
        guard let d = Dialect.allCases.first(where: { $0.key == key }) else { return nil }
        self = d
    }

    /// For the menu.
    var name: String {
        switch self {
        case .darija: return "Darija (Moroccan)"
        case .standard: return "Standard Arabic"
        case .automatic: return "Automatic"
        case .egyptian: return "Egyptian"
        case .levantine: return "Levantine"
        case .gulf: return "Gulf"
        case .iraqi: return "Iraqi"
        }
    }

    /// For the candidate window and the toast.
    var label: String {
        switch self {
        case .darija: return "Darija"
        case .standard: return "Standard"
        default: return name
        }
    }

    var arabicLabel: String {
        switch self {
        case .darija: return "دارجة"
        case .standard: return "فصحى"
        case .automatic: return "تلقائي"
        case .egyptian: return "مصري"
        case .levantine: return "شامي"
        case .gulf: return "خليجي"
        case .iraqi: return "عراقي"
        }
    }

    /// The engine's Arabic name for a dialect code (what Automatic guessed).
    static func arabicName(code: String) -> String {
        ["MSA": "فصحى", "LEV": "شامي", "EGY": "مصري", "GLF": "خليجي", "IRQ": "عراقي", "MAG": "مغربي"][code] ?? code
    }

    /// The footer of the candidate window. `code`: the list's dialect (Automatic shows its guess).
    func footer(code: String) -> String {
        self == .automatic ? "\(arabicLabel) (\(Dialect.arabicName(code: code))) · \(label)" : "\(arabicLabel) · \(label)"
    }
}

enum CommitHow: UInt32 {
    /// `pick`: an explicit choice (arrows then Space, Option+number, click), with a space.
    case space = 0, enter = 1, punct = 2, rawSpace = 3, raw = 4, pick = 5
}

struct LearnedItem: Decodable {
    let latin: String
    let word: String
    let raw: Bool
}

/// A writing profile's contents (or why it could not be read or written).
struct ProfileResult: Decodable {
    var ok = false
    var error = ""
    var name = ""
    var entries = 0
    var chosen = 0
    /// Chosen words that are not in the dictionary.
    var own = 0
    var often = 0
    var rejected = 0
    var latin = 0
    var skipped = 0

    var summary: String {
        var parts = ["\(chosen) chosen" + (own > 0 ? " (\(own) of them your own words)" : "")]
        if often > 0 { parts.append("\(often) accepted often") }
        if rejected > 0 { parts.append("\(rejected) rejected") }
        if latin > 0 { parts.append("\(latin) kept in Latin") }
        return "\(entries) entries: " + parts.joined(separator: ", ")
    }
}

/// The base profile under the personal learning.
struct BaseInfo: Decodable {
    var name = ""
    var entries = 0
    /// "own" (in the user folder), "bundled" (came inside the app) or "none".
    var source = "none"
    var isActive: Bool { source != "none" && entries > 0 }
}

/// The default word list in use (counts).
struct DefaultWordsInfo: Decodable {
    var words = 0
    var names = 0
}

/// Words typed over some days, and how many times the first suggestion was right.
struct ScoreTotals: Decodable {
    var committed = 0
    var kept = 0
    var picked = 0
    var corrected = 0
}

/// Menu lines (kept here so the tests can check them).
enum MenuText {
    static func score(_ t: ScoreTotals, days: Int = 7) -> String {
        guard t.committed > 0 else { return "First choice right: no words yet (last \(days) days)" }
        let pct = Int((Double(t.kept) * 100 / Double(t.committed)).rounded())
        return "First choice right: \(pct)% of \(t.committed) words (last \(days) days)"
    }

    static func base(_ b: BaseInfo) -> String {
        guard b.isActive else { return "Base: none (Kanmli's own suggestions)" }
        let name = b.name.isEmpty ? "writing profile" : "“\(b.name)”"
        let from = b.source == "bundled" ? ", came with this copy" : ""
        return "Base: \(name), \(b.entries) entries\(from)"
    }

    /// Under the dialects in the menu.
    static let untunedDialects = "Egyptian, Levantine, Gulf, Iraqi: not tuned by Kanmli"
}

/// Swift wrapper over the Rust engine. One per process; used from the main thread only.
final class Engine {
    private var kn: OpaquePointer?
    private let decoder = JSONDecoder()
    private(set) var loadError: String?

    /// The app's engine: the model inside the bundle, learning in Application Support, the default
    /// word list and a packaged writing profile from the bundle.
    static let shared: Engine = {
        if !Engine.homeIsOverridden { Migration.atFirstStart() }
        guard let model = Bundle.main.url(forResource: "type3arabi", withExtension: "dat") else {
            return Engine(error: "type3arabi.dat is missing from the app bundle")
        }
        let e = Engine(model: model, userDirectory: Engine.userDirectory)
        e.setDefaultWords(Bundle.main.url(forResource: "default-words", withExtension: "tsv"))
        e.setBundledBase(Bundle.main.url(forResource: "base", withExtension: Engine.profileExtension))
        return e
    }()

    /// Writing profiles: `My writing.kanmli` (`.lyprofile` files of version 0.3 load too).
    static let profileExtension = "kanmli"

    /// Where the listing of a profile saved at `profile` goes: `<name> - listing.txt` next to it.
    /// `replacing`: the profile was there already (the save panel asked before replacing it), so its
    /// listing is replaced with it. For a new profile, a file that already has the listing's name is
    /// someone else's: it is kept, and the listing gets the first free name (`<name> - listing 2.txt`).
    static func listingURL(for profile: URL, replacing: Bool) -> URL {
        let stem = profile.deletingPathExtension().lastPathComponent
        let folder = profile.deletingLastPathComponent()
        let usual = folder.appendingPathComponent("\(stem) - listing.txt")
        if replacing { return usual }
        var url = usual, n = 2
        while FileManager.default.fileExists(atPath: url.path) {
            url = folder.appendingPathComponent("\(stem) - listing \(n).txt")
            n += 1
        }
        return url
    }

    /// `$KANMLI_HOME` is set (tests, `--top`): nothing is copied from an earlier build.
    static var homeIsOverridden: Bool {
        !(ProcessInfo.processInfo.environment["KANMLI_HOME"] ?? "").isEmpty
    }

    /// `~/Library/Application Support/Kanmli`, or `$KANMLI_HOME`.
    static var homeDirectory: URL {
        if let home = ProcessInfo.processInfo.environment["KANMLI_HOME"], !home.isEmpty {
            return URL(fileURLWithPath: home, isDirectory: true)
        }
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return base.appendingPathComponent("Kanmli", isDirectory: true)
    }

    /// The learned words, the base and the score: `<home>/user` (backups go to `<home>/backups`).
    static var userDirectory: URL { homeDirectory.appendingPathComponent("user", isDirectory: true) }

    /// `userDirectory` nil: nothing is learned on disk.
    init(model: URL, userDirectory: URL?) {
        if let u = userDirectory {
            try? FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
        }
        kn = model.path.withCString { m in
            if let u = userDirectory { return u.path.withCString { kanmli_open(m, $0) } }
            return kanmli_open(m, nil)
        }
        if kn == nil {
            loadError = "the model could not be loaded"
            NSLog("Kanmli: the model could not be loaded from \(model.path)")
        }
        setDialect(Settings.dialect)
        setLearning(Settings.learning)
        updateTimeZone()
    }

    private init(error: String) {
        loadError = error
        NSLog("Kanmli: \(error)")
    }

    /// Close the session (waits up to 500 ms for learned words to reach the disk).
    func close() {
        if let kn { kanmli_close(kn) }
        kn = nil
    }

    var isReady: Bool { kn != nil }

    private func list(_ p: UnsafePointer<CChar>?) -> CandidateList {
        guard let p else { return CandidateList() }
        let data = Data(bytes: p, count: strlen(p))
        return (try? decoder.decode(CandidateList.self, from: data)) ?? CandidateList()
    }

    func push(_ ch: Character) -> CandidateList {
        guard let kn, let scalar = ch.unicodeScalars.first, ch.unicodeScalars.count == 1 else {
            return CandidateList(accepted: false)
        }
        return list(kanmli_push(kn, scalar.value))
    }

    func pop() -> CandidateList { kn.map { list(kanmli_pop($0)) } ?? CandidateList() }
    func current() -> CandidateList { kn.map { list(kanmli_list($0)) } ?? CandidateList() }

    func commit(index: Int, how: CommitHow) -> CommitResult {
        guard let kn, let p = kanmli_commit(kn, UInt32(max(0, index)), how.rawValue) else { return CommitResult() }
        let data = Data(bytes: p, count: strlen(p))
        return (try? decoder.decode(CommitResult.self, from: data)) ?? CommitResult()
    }

    func reopen(latin: String, rank: Int) -> CandidateList {
        guard let kn else { return CandidateList() }
        return latin.withCString { list(kanmli_reopen(kn, $0, UInt32(max(0, rank)))) }
    }

    func reset() { if let kn { kanmli_reset(kn) } }
    func clearContext() { if let kn { kanmli_clear_context(kn) } }
    func setDialect(_ d: Dialect) { if let kn { kanmli_set_dialect(kn, d.rawValue) } }
    func setLearning(_ on: Bool) { if let kn { kanmli_set_learning(kn, on) } }
    func forget() {
        guard let kn else { return }
        kanmli_forget(kn)
        _ = kanmli_flush(kn, 1000)
    }
    func flush() { if let kn { _ = kanmli_flush(kn, 500) } }

    /// A correction of a word committed for `key`: `wrong` became `final`. True if it was learned
    /// (learning on, `final` Arabic and close to `wrong`).
    @discardableResult
    func correct(key: String, wrong: String, final: String) -> Bool {
        guard let kn else { return false }
        return key.withCString { k in wrong.withCString { w in final.withCString { f in kanmli_correct(kn, k, w, f) } } }
    }

    /// Cancel the pending weak vote of a word that was reopened or deleted right after it was typed.
    func cancelWeak(key: String, word: String) {
        guard let kn else { return }
        _ = key.withCString { k in word.withCString { w in kanmli_cancel_weak(kn, k, w) } }
    }

    /// Typing ended in the text field: the plain-Space votes still waiting for a correction are written.
    func settle() { if let kn { kanmli_settle(kn) } }

    /// Letters for 1–2 Latin characters typed inside an Arabic word (pos 0 start, 1 middle, 2 end).
    func letters(_ latin: String, pos: Int) -> [String] {
        guard let kn else { return [] }
        struct Letters: Decodable { let items: [CandidateList.Item] }
        guard let p = latin.withCString({ kanmli_letters(kn, $0, UInt32(pos)) }) else { return [] }
        let l = try? decoder.decode(Letters.self, from: Data(bytes: p, count: strlen(p)))
        return l?.items.map(\.t) ?? []
    }

    func recent(_ n: Int) -> [LearnedItem] {
        guard let kn, let p = kanmli_recent(kn, UInt32(n)) else { return [] }
        return (try? decoder.decode([LearnedItem].self, from: Data(bytes: p, count: strlen(p)))) ?? []
    }

    func forgetItem(latin: String, word: String) {
        guard let kn else { return }
        latin.withCString { l in word.withCString { w in kanmli_forget_item(kn, l, w) } }
    }

    // MARK: Writing profiles, base and score

    private func decode<T: Decodable>(_ p: UnsafePointer<CChar>?, _ fallback: T) -> T {
        guard let p else { return fallback }
        return (try? decoder.decode(T.self, from: Data(bytes: p, count: strlen(p)))) ?? fallback
    }

    private static func failed(_ why: String) -> ProfileResult {
        var r = ProfileResult()
        r.error = why
        return r
    }

    /// The local time zone, for the per-day score.
    func updateTimeZone() {
        if let kn { kanmli_set_utc_offset(kn, Int32(TimeZone.current.secondsFromGMT())) }
    }

    /// The default word list (`data/default-words.tsv`, copied into the app when it is built).
    @discardableResult
    func setDefaultWords(_ url: URL?) -> Int {
        guard let kn else { return -1 }
        if let url { return Int(url.path.withCString { kanmli_set_default_words(kn, $0) }) }
        return Int(kanmli_set_default_words(kn, nil))
    }

    func defaultWordsInfo() -> DefaultWordsInfo {
        guard let kn else { return DefaultWordsInfo() }
        return decode(kanmli_default_words_info(kn), DefaultWordsInfo())
    }

    /// A writing profile that came inside the app: the base until one is loaded or the base is removed.
    func setBundledBase(_ url: URL?) {
        guard let kn else { return }
        if let url { url.path.withCString { kanmli_set_bundled_base(kn, $0) } } else { kanmli_set_bundled_base(kn, nil) }
    }

    func baseInfo() -> BaseInfo {
        guard let kn else { return BaseInfo() }
        return decode(kanmli_base_info(kn), BaseInfo())
    }

    func checkProfile(_ url: URL) -> ProfileResult {
        guard let kn else { return Self.failed(loadError ?? "not ready") }
        return url.path.withCString { decode(kanmli_check_profile(kn, $0), Self.failed("unreadable")) }
    }

    /// Save how you write (the base with your own learning over it) and a listing to read before sharing.
    func saveProfile(to url: URL, listing: URL?, name: String) -> ProfileResult {
        guard let kn else { return Self.failed(loadError ?? "not ready") }
        return url.path.withCString { p in
            name.withCString { n in
                if let listing {
                    return listing.path.withCString { l in decode(kanmli_save_profile(kn, p, l, n), Self.failed("not saved")) }
                }
                return decode(kanmli_save_profile(kn, p, nil, n), Self.failed("not saved"))
            }
        }
    }

    /// Fold your own learning into the base on this Mac (after a backup).
    func useAsBase() -> ProfileResult {
        guard let kn else { return Self.failed(loadError ?? "not ready") }
        return decode(kanmli_use_as_base(kn), Self.failed("not done"))
    }

    /// Load a profile (after a backup) as the base, or into your own learning.
    func loadProfile(_ url: URL, asBase: Bool) -> ProfileResult {
        guard let kn else { return Self.failed(loadError ?? "not ready") }
        return url.path.withCString { decode(kanmli_load_profile(kn, $0, asBase), Self.failed("not loaded")) }
    }

    @discardableResult
    func removeBase() -> Bool {
        guard let kn else { return false }
        return kanmli_remove_base(kn)
    }

    func score(days: Int) -> ScoreTotals {
        guard let kn else { return ScoreTotals() }
        return decode(kanmli_score(kn, UInt32(max(1, days))), ScoreTotals())
    }

    /// The first suggestion for `latin` typed from scratch (with what was learned and the base).
    func top(_ latin: String) -> String? {
        reset()
        clearContext()
        var l = CandidateList()
        for ch in latin { l = push(ch) }
        reset()
        return l.items.first?.t
    }

    static func arabicPunctuation(_ c: Character) -> Character {
        guard let s = c.unicodeScalars.first, c.unicodeScalars.count == 1,
              let r = Unicode.Scalar(kanmli_arabic_punct(s.value)) else { return c }
        return Character(r)
    }
}
