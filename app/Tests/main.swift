// Off-screen tests of the input method: the real Composer, KeyLayout and Rust engine, driven by
// synthetic key presses (key codes found in the real French-PC and US layouts) into a mock text client.
// Run with scripts/test.sh.
import Cocoa

let root = URL(fileURLWithPath: ProcessInfo.processInfo.environment["KANMLI_ROOT"] ?? FileManager.default.currentDirectoryPath)
let model = root.appendingPathComponent("models/type3arabi.dat")
let suite = "kanmli.tests.\(getpid())"
Settings.store = UserDefaults(suiteName: suite)!
var tempDirs: [URL] = []
func cleanupAndExit(_ code: Int32) -> Never {
    for d in tempDirs { try? FileManager.default.removeItem(at: d) }
    UserDefaults().removePersistentDomain(forName: suite)
    exit(code)
}

var passed = 0, failed = 0
setbuf(stdout, nil)
let verbose = ProcessInfo.processInfo.environment["VERBOSE"] != nil
func check(_ ok: Bool, _ what: String, _ detail: @autoclosure () -> String = "") {
    if ok { passed += 1; if verbose { print("ok: \(what)") } } else { failed += 1; print("FAIL: \(what) \(detail())") }
}

// MARK: - Mocks

/// A text field: text, marked range, caret. Keys the composer does not use get the usual host behaviour.
final class MockClient: TextClient {
    let text = NSMutableString()
    var marked: NSRange?
    var sel = NSRange(location: 0, length: 0)

    func insert(_ t: String) {
        let r = marked ?? sel
        text.replaceCharacters(in: r, with: t)
        sel = NSRange(location: r.location + (t as NSString).length, length: 0)
        marked = nil
    }
    func setMarked(_ t: String, replacing range: NSRange?) {
        let r = range ?? marked ?? sel
        text.replaceCharacters(in: r, with: t)
        let n = (t as NSString).length
        marked = n > 0 ? NSRange(location: r.location, length: n) : nil
        sel = NSRange(location: r.location + n, length: 0)
    }
    func selectedRange() -> NSRange { sel }
    /// Reads past the end are clamped, like NSTextView does.
    func text(in r: NSRange) -> String? {
        guard r.location >= 0, r.location <= text.length else { return nil }
        return text.substring(with: NSRange(location: r.location, length: min(r.length, text.length - r.location)))
    }
    func caretRect() -> NSRect { NSRect(x: 100, y: 500, width: 1, height: 18) }

    /// What the app does with a key the input method passed on.
    func host(_ k: KeyPress) {
        switch k.keyCode {
        case Key.space: insert(" ")
        case Key.ret, Key.enter: insert("\n")
        case Key.tab: insert("\t")
        case Key.delete where sel.location > 0:
            text.deleteCharacters(in: NSRange(location: sel.location - 1, length: 1))
            sel.location -= 1
        case Key.forwardDelete where sel.location < text.length:
            text.deleteCharacters(in: NSRange(location: sel.location, length: 1))
        case Key.left where sel.location > 0: sel.location -= 1
        case Key.right where sel.location < text.length: sel.location += 1
        default: break
        }
    }
    var string: String { text as String }
}

final class MockDisplay: CandidateDisplay {
    var visible = false
    var lastToast: String?
    func show(list: CandidateList, selected: Int, expanded: Bool, dialect: Dialect, caret: NSRect) { visible = true }
    func toast(_ text: String, dialect: Dialect, caret: NSRect) { lastToast = text }
    func hide() { visible = false }
}

// MARK: - Typing helpers

struct Typist {
    let composer: Composer
    let client = MockClient()
    let layout: KeyLayout

    func press(_ k: KeyPress) {
        if !composer.handle(k, client: client) { client.host(k) }
    }
    func key(_ code: UInt16, shift: Bool = false, option: Bool = false, control: Bool = false) {
        press(KeyPress(keyCode: code, shift: shift, option: option, control: control))
    }
    /// Type `s` the way a person would on this layout: digits on the digit row without Shift
    /// (the AZERTY rule turns them into digits), everything else by the key that gives it.
    func type(_ s: String) {
        for ch in s {
            switch ch {
            case " ": key(Key.space)
            case "\n": key(Key.ret)
            default:
                if let code = Key.digitRow.first(where: { $0.value == ch })?.key, Key.arabiziDigits.contains(ch) {
                    key(code)
                } else if let k = layout.key(for: ch) {
                    key(k.code, shift: k.shift)
                } else {
                    check(false, "no key for \(ch) on \(layout.id)")
                }
            }
        }
    }
}

func makeComposer(_ layoutID: String, userDir: URL? = nil) -> (Composer, Engine) {
    Settings.letters = KeyLayout.isFrench(layoutID) ? .french : .us
    let engine = Engine(model: model, userDirectory: userDir)
    let c = Composer(engine: engine, display: MockDisplay())
    c.activate()
    return (c, engine)
}

func fresh(_ layoutID: String) -> Typist {
    let (c, _) = makeComposer(layoutID)
    return Typist(composer: c, layout: c.layout!)
}

// MARK: - Learning across a process restart (child mode)

let args = CommandLine.arguments
if args.count == 3, args[1] == "correct-1" || args[1] == "correct-2" {
    let (c, engine) = makeComposer(KeyLayout.frenchPC, userDir: URL(fileURLWithPath: args[2]))
    let t = Typist(composer: c, layout: c.layout!)
    t.type("9dim ")
    if args[1] == "correct-1" {   // add the missing ي inside the word, then go on typing
        c.mouseDown(); t.client.sel = NSRange(location: 2, length: 0)
        t.type("i"); t.key(Key.space)
        c.mouseDown(); t.client.sel = NSRange(location: t.client.text.length, length: 0)
        t.type("daba ")
    }
    c.deactivate(client: t.client)
    engine.close()
    print(t.client.string.split(separator: " ").first.map(String.init) ?? "")
    exit(0)
}
if args.count == 3, args[1] == "learn-1" || args[1] == "learn-2" {
    let (c, engine) = makeComposer(KeyLayout.frenchPC, userDir: URL(fileURLWithPath: args[2]))
    let t = Typist(composer: c, layout: c.layout!)
    t.type("salam")
    if args[1] == "learn-1" {
        t.key(Key.down)   // pick the second candidate: the correction to remember
    }
    t.key(Key.space)
    engine.close()
    print(t.client.string.trimmingCharacters(in: .whitespaces))
    exit(0)
}

// MARK: - Key translation

guard let fr = KeyLayout(id: KeyLayout.frenchPC), let us = KeyLayout(id: KeyLayout.us) else {
    print("FAIL: French-PC or US layout data not found"); cleanupAndExit(1)
}
let frExpect: [(UInt16, Bool, String)] = [
    (12, false, "a"), (0, false, "q"), (13, false, "z"), (6, false, "w"), (46, false, ","), (41, false, "m"),
    (46, true, "?"), (43, false, ";"), (18, false, "&"), (19, false, "é"), (19, true, "2"), (20, false, "\""),
    (21, false, "'"), (23, false, "("), (22, false, "-"), (26, false, "è"), (28, false, "_"), (25, false, "ç"),
    (29, false, "à"), (20, true, "3"),
]
for (code, shift, want) in frExpect {
    let got = fr.peek(keyCode: code, shift: shift)
    check(got == want, "French-PC key \(code) shift=\(shift)", "got \(got) want \(want)")
}
let usExpect: [(UInt16, Bool, String)] = [
    (12, false, "q"), (0, false, "a"), (13, false, "w"), (6, false, "z"), (46, false, "m"), (41, false, ";"),
    (19, false, "2"), (19, true, "@"), (21, false, "4"), (20, true, "#"),
]
for (code, shift, want) in usExpect {
    let got = us.peek(keyCode: code, shift: shift)
    check(got == want, "US key \(code) shift=\(shift)", "got \(got) want \(want)")
}
// French dead key: ^ then e gives ê.
let frDead = KeyLayout(id: KeyLayout.frenchPC)!
check(frDead.translate(keyCode: 33).isEmpty && frDead.hasPendingDeadKey, "French-PC ^ is a dead key")
check(frDead.translate(keyCode: 14) == "ê", "French-PC ^ then e gives ê")
// Arabic layouts are never used for letters.
check(KeyLayout(id: "com.apple.keylayout.Arabic") == nil, "Arabic layout refused as a letters layout")
Settings.letters = .follow
Settings.lastLatinLayout = "com.apple.keylayout.Arabic"
do {
    let (c, _) = makeComposer(KeyLayout.us)   // sets letters = .us; force follow again below
    Settings.letters = .follow
    c.reloadLayout()
    check(c.layout?.id == KeyLayout.us, "an Arabic 'last layout' falls back to US", "got \(c.layout?.id ?? "nil")")
    Settings.lastLatinLayout = nil
}

// Digit-row rule on French-PC.
do {
    let t = fresh(KeyLayout.frenchPC)
    let c = t.composer
    func ch(_ code: UInt16, shift: Bool = false) -> String? { c.character(for: KeyPress(keyCode: code, shift: shift)) }
    check(ch(20) == "3", "AZERTY: key 3 gives 3 at the start of a word")
    check(ch(22) == "6" && ch(28) == "8" && ch(19) == "2", "AZERTY: keys 6 8 2 give digits")
    check(ch(18) == "&" && ch(29) == "à", "AZERTY: keys 1 and 0 keep & à outside a number")
    check(ch(21) == "'", "AZERTY: key 4 is the apostrophe")
    check(ch(20, shift: true) == "\"" && ch(22, shift: true) == "-" && ch(23, shift: true) == "(",
          "AZERTY: Shift+3/6/5 give \" - (")
    check(ch(18, shift: true) == "1", "AZERTY: Shift+1 still gives 1")
    Settings.digitRow = .off
    check(ch(20) == "\"", "digit row off: key 3 gives \"")
    Settings.digitRow = .automatic
    let u = fresh(KeyLayout.us)
    check(u.composer.character(for: KeyPress(keyCode: 20)) == "3", "US: key 3 gives 3")
    check(u.composer.character(for: KeyPress(keyCode: 20, shift: true)) == "#", "US: Shift+3 gives #")
}

// MARK: - Typing, both layouts

for layoutID in [KeyLayout.frenchPC, KeyLayout.us] {
    let L = layoutID == KeyLayout.frenchPC ? "French-PC" : "US"
    Settings.dialect = .darija

    var t = fresh(layoutID)
    t.type("wach 3ndek lwa9t daba ")
    check(t.client.string == "واش عندك الوقت دابا ", "\(L): Darija sentence with Space only", "got «\(t.client.string)»")

    t = fresh(layoutID)
    t.type("hal yumkin ta2jil almaw3id ")
    check(t.client.string == "هل يمكن تأجيل الموعد ", "\(L): standard sentence, in Darija", "got «\(t.client.string)»")

    Settings.dialect = .standard
    t = fresh(layoutID)
    t.type("hal yumkin ta2jil almaw3id ")
    check(t.client.string == "هل يمكن تأجيل الموعد ", "\(L): standard sentence, in standard Arabic", "got «\(t.client.string)»")
    Settings.dialect = .darija

    // Letters really follow the layout: on French-PC the key labelled Q on the keycap types a.
    t = fresh(layoutID)
    t.key(layoutID == KeyLayout.frenchPC ? 12 : 0)
    check(t.composer.list.raw == "a", "\(L): the layout's own 'a' key types a", "raw=\(t.composer.list.raw)")
}

do {   // Enter, Esc, Shift+Space, mixed Arabic and Latin
    var t = fresh(KeyLayout.frenchPC)
    t.type("daba"); t.key(Key.ret)
    check(t.client.string == "دابا", "Enter inserts without space or newline", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)
    t.type("Zoom"); t.key(Key.escape)
    check(t.client.string == "Zoom", "Esc keeps the Latin")

    t = fresh(KeyLayout.frenchPC)
    t.type("wach "); t.type("Zoom"); t.key(Key.space, shift: true); t.type("daba ")
    check(t.client.string == "واش Zoom دابا ", "mixed Arabic and Latin on one line", "got «\(t.client.string)»")
}

do {   // choosing another candidate: arrow, Tab, Option+number, click
    var t = fresh(KeyLayout.frenchPC)
    t.type("salam")
    let second = t.composer.list.items[1].t
    t.key(Key.down); t.key(Key.space)
    check(t.client.string == second + " ", "Down then Space inserts the second candidate")

    t = fresh(KeyLayout.frenchPC)
    t.type("salam"); t.key(19, option: true)   // ⌥2
    check(t.client.string == second + " ", "⌥2 inserts the second candidate", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)
    t.type("salam"); t.key(Key.tab); t.key(Key.tab); t.key(Key.tab, shift: true); t.key(Key.ret)
    check(t.client.string == second, "Tab, Tab, Shift+Tab then Enter", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)
    t.type("salam"); t.composer.pick(1, client: t.client)
    check(t.client.string == second + " ", "clicking a row inserts it")

    t = fresh(KeyLayout.frenchPC)   // Up from the first wraps to the last Arabic candidate
    t.type("salam"); let n = t.composer.list.items.count - 1
    t.key(Key.up)
    check(t.composer.selected == n - 1 && t.composer.expanded, "Up wraps and expands the list")
}

do {   // Backspace
    var t = fresh(KeyLayout.frenchPC)
    t.type("wachx"); t.key(Key.delete)
    check(t.composer.list.raw == "wach" && t.client.string == "wach", "Backspace while typing edits the Latin")
    t.key(Key.delete); t.key(Key.delete); t.key(Key.delete); t.key(Key.delete)
    check(!t.composer.composing && t.client.string.isEmpty, "Backspace to empty ends the word")

    t = fresh(KeyLayout.frenchPC)
    t.type("salam ")
    let first = t.client.string
    t.key(Key.delete)   // the app deletes the space
    check(t.client.string == String(first.dropLast()), "first Backspace after Space deletes the space")
    t.key(Key.delete)   // reopens the word
    check(t.composer.composing && t.composer.list.raw == "salam" && t.client.string == "salam",
          "second Backspace reopens the word as its Latin", "got «\(t.client.string)»")
    let second = t.composer.list.items[1].t
    t.key(Key.down); t.key(Key.space)
    check(t.client.string == second + " ", "re-chosen word replaces the old one", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)   // the text before the caret changed: Backspace just deletes
    t.type("daba "); t.key(Key.delete)
    t.client.insert("x")
    t.key(Key.delete)
    check(!t.composer.composing, "no reopen when the text before the caret is not the word")
}

do {   // punctuation and numbers
    var t = fresh(KeyLayout.frenchPC)
    t.type("kidayr?")
    check(t.client.string.hasSuffix("؟") && !t.composer.composing, "? after an Arabic word gives ؟", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)
    t.type("wach,")
    check(t.client.string == "واش،", ", after an Arabic word gives ،", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)
    t.type("daba ;")
    check(t.client.string == "دابا ؛", "; after an Arabic word and a space gives ؛", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)
    t.type("ok"); t.key(Key.escape); t.type("?")
    check(t.client.string == "ok?", "? after Latin stays ?", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)
    t.key(19); t.key(29); t.key(19); t.key(22); t.key(Key.space)   // the 2 0 2 6 keys, no Shift
    check(t.client.string == "2026 ", "AZERTY: 2 0 2 6 without Shift is the number 2026", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)
    t.key(19); t.key(29); t.key(19); t.key(21); t.key(Key.space)   // 2 0 2 4: key 4 inside a number
    check(t.client.string == "2024 ", "AZERTY: key 4 inside a number gives 4", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)
    t.key(20); t.key(21)   // 3 then the apostrophe key
    check(t.composer.list.raw == "3'", "AZERTY: 3 then key 4 gives 3'", "raw=\(t.composer.list.raw)")

    t = fresh(KeyLayout.us)
    t.type("2026 ")
    check(t.client.string == "2026 ", "US: digits only stay a number")

    t = fresh(KeyLayout.frenchPC)   // idle punctuation follows the letters layout
    t.key(46, shift: true)
    check(t.client.string == "?", "AZERTY: the , key with Shift types ? between words", "got «\(t.client.string)»")

    t = fresh(KeyLayout.frenchPC)   // dead key then a vowel starts a word with ê folded to e
    t.key(33); t.key(14)
    check(t.composer.list.raw == "ê", "AZERTY dead key ^ + e starts a word", "raw=\(t.composer.list.raw)")
}

do {   // dialects and ⌃⇧D
    Settings.dialect = .darija
    Settings.previousDialect = .standard
    let t = fresh(KeyLayout.frenchPC)
    t.type("ila")
    t.key(Key.d, shift: true, control: true)
    check(Settings.dialect == .standard && t.composer.list.dialect == "MSA" && t.composer.list.raw == "ila",
          "⌃⇧D switches to standard Arabic and re-ranks the open word")
    t.key(Key.space)
    t.key(Key.d, shift: true, control: true)
    check(Settings.dialect == .darija && (t.composer.display as! MockDisplay).lastToast?.contains("Darija") == true,
          "⌃⇧D between words switches back and shows a toast")
    // Choosing another dialect in the menu: ⌃⇧D then switches between it and the one before.
    t.composer.setDialect(.egyptian)
    check(Settings.dialect == .egyptian && Settings.previousDialect == .darija, "choosing Egyptian keeps Darija for ⌃⇧D")
    t.key(Key.d, shift: true, control: true)
    check(Settings.dialect == .darija && Settings.previousDialect == .egyptian, "⌃⇧D goes back to Darija")
    t.key(Key.d, shift: true, control: true)
    check(Settings.dialect == .egyptian, "and to Egyptian again: the last two used")
    let t2 = fresh(KeyLayout.frenchPC)
    t2.type("ila")
    check(t2.composer.list.dialect == "EGY", "the dialect is remembered by a new session", t2.composer.list.dialect)
    for d in Dialect.menuOrder where d != .automatic {
        t2.composer.setDialect(d)
        let code = ["darija": "MAG", "standard": "MSA", "egyptian": "EGY", "levantine": "LEV", "gulf": "GLF", "iraqi": "IRQ"][d.key]
        check(t2.composer.engine.current().dialect == code, "the menu's \(d.name) reaches the engine")
    }
    t2.composer.setDialect(.automatic)
    check(Settings.dialect == .automatic && Dialect.automatic.footer(code: "MAG") == "تلقائي (مغربي) · Automatic",
          "Automatic shows its guess in the footer")
    check(Dialect.darija.footer(code: "MAG") == "دارجة · Darija" && Dialect.standard.footer(code: "MSA") == "فصحى · Standard",
          "the footer of a fixed dialect")
    check(Dialect.menuOrder.filter { !$0.isTuned && $0 != .automatic }.map(\.name).joined(separator: ", ")
          == MenuText.untunedDialects.components(separatedBy: ":").first, "the menu note names the dialects not tuned")
    Settings.dialect = .darija
    Settings.previousDialect = .standard
}

do {   // other keys while typing
    let t = fresh(KeyLayout.frenchPC)
    t.type("daba")
    t.press(KeyPress(keyCode: 1, command: true))   // ⌘S
    check(!t.composer.composing && t.client.string == "دابا", "⌘-shortcut keeps the highlighted word first")
}

// MARK: - Learning from the final word

/// A typist with learning on, in a fresh learning folder.
func learningTypist(_ layoutID: String = KeyLayout.frenchPC) -> (Typist, Engine, URL) {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("kanmli-learn-\(UUID().uuidString)")
    tempDirs.append(dir)
    Settings.learning = true
    let (c, e) = makeComposer(layoutID, userDir: dir)
    return (Typist(composer: c, layout: c.layout!), e, dir)
}

/// Close `engine` (learning reaches the disk), reopen the folder, return the first word for `latin`
/// and what the folder says it learned.
func reopenTop(_ engine: Engine, _ dir: URL, _ latin: String) -> (String, [LearnedItem]) {
    engine.close()
    let e2 = Engine(model: model, userDirectory: dir)
    var l = CandidateList()
    for ch in latin { l = e2.push(ch) }
    e2.reset()
    let r = e2.recent(10)
    e2.close()
    return (l.items.first?.t ?? "", r)
}

func place(_ t: Typist, at loc: Int) {
    t.composer.mouseDown()
    t.client.sel = NSRange(location: loc, length: 0)
}

do {   // route b: the caret goes into the word and a missing letter is added with the letter picker
    let (t, e, dir) = learningTypist()
    t.type("9dim ")
    let first = t.client.string.trimmingCharacters(in: .whitespaces)
    check(first == "قدم", "precondition: 9dim gives قدم first", "got «\(first)»")
    place(t, at: 2)
    t.type("i")
    check(t.composer.letterMode && t.composer.list.items.first?.t == "ي",
          "inside a word, i gives letters, ي first", "\(t.composer.list.items.map(\.t))")
    t.key(Key.space)
    check(t.client.string == "قديم ", "Space inserts the letter, no space", "got «\(t.client.string)»")
    place(t, at: t.client.text.length)
    t.type("daba ")
    let (top, learned) = reopenTop(e, dir, "9dim")
    check(top == "قديم", "route b: the edited word is learned for the original Latin", "got «\(top)»")
    check(!learned.contains { $0.latin == "i" }, "the letter typed inside the word is not learned as a word")
    check(learned.contains { $0.latin == "9dim" && $0.word == "قديم" }, "recently learned lists 9dim → قديم")
}

do {   // the letter list for a
    let (t, _, _) = learningTypist()
    t.type("daba ")
    place(t, at: 1)
    t.type("a")
    let l = t.composer.list.items.map(\.t)
    check(t.composer.letterMode && l.first == "ا" && l.contains("ى") && l.contains("ع"),
          "a inside a word offers ا first, and ى ع", "\(l)")
    t.key(Key.escape)
}

do {   // letter picker details
    let (t, _, _) = learningTypist()
    t.type("daba ")
    place(t, at: 2)
    t.type("t")
    let letters = t.composer.list.items.map(\.t)
    check(["ت", "ط", "ة"].allSatisfy(letters.contains), "t inside a word offers ت ط ة", "\(letters)")
    t.key(19, option: true)   // ⌥2
    check(t.client.string.hasPrefix("دا" + letters[1]), "⌥2 inserts the second letter", "got «\(t.client.string)»")
    place(t, at: 1)
    t.type("bar")
    check(!t.composer.letterMode && t.composer.list.items.count > 1, "three characters: words again")
    t.key(Key.escape)
}

do {   // a joiner's next word attaches: no letter mode
    let (t, _, _) = learningTypist()
    t.type("el ")
    t.type("yom")
    check(!t.composer.letterMode, "after the article joiner, typing continues the word")
    t.key(Key.space)
    check(t.client.string.hasPrefix("ال") && !t.client.string.hasPrefix("ال "), "el + yom attaches", "got «\(t.client.string)»")
}

do {   // route a: reopen with Backspace, edit the Latin, commit another word
    let (t, e, dir) = learningTypist()
    t.type("9dim ")
    let w1 = t.client.string.trimmingCharacters(in: .whitespaces)
    t.key(Key.delete); t.key(Key.delete)
    check(t.composer.composing && t.composer.list.raw == "9dim", "route a: Backspace twice reopens")
    t.key(Key.delete); t.key(Key.delete); t.type("iim")   // 9dim → 9diim
    if let i = t.composer.list.items.firstIndex(where: { $0.t == "قديم" }), i < 9 {
        t.key(Key.digitRow.first { $0.value == Character(String(i + 1)) }!.key, option: true)
        let (top, _) = reopenTop(e, dir, "9dim")
        check(top == "قديم" && w1 != "قديم", "route a: 9dim learns قديم", "first «\(w1)», now «\(top)»")
    } else {
        check(false, "route a: قديم in the list for 9diim", "\(t.composer.list.items.map(\.t))")
    }
}

do {   // route c: reopen, erase, retype with another spelling
    let (t, e, dir) = learningTypist()
    t.type("9dim ")
    let w1 = t.client.string.trimmingCharacters(in: .whitespaces)
    t.key(Key.delete); t.key(Key.delete)
    for _ in 0..<4 { t.key(Key.delete) }
    check(!t.composer.composing && t.client.string.isEmpty, "route c: the reopened word erased")
    t.type("9diim")
    if let i = t.composer.list.items.firstIndex(where: { $0.t == "قديم" }), i < 9 {
        t.key(Key.digitRow.first { $0.value == Character(String(i + 1)) }!.key, option: true)
    } else {
        check(false, "route c: قديم in the list for 9diim", "\(t.composer.list.items.map(\.t))")
    }
    let w2 = t.client.string.trimmingCharacters(in: .whitespaces)
    let (top, _) = reopenTop(e, dir, "9dim")
    check(w2 == "قديم" && w1 != w2 && top == w2, "route c: 9dim learns the retyped word", "first «\(w1)», retyped «\(w2)», now «\(top)»")
}

do {   // guards: Latin left inside the word, too late, learning off
    var (t, e, dir) = learningTypist()
    t.type("9dim ")
    place(t, at: 2); t.type("i"); t.key(Key.escape)   // keeps the Latin a inside: not an Arabic word
    place(t, at: t.client.text.length); t.type("daba ")
    var (top, learned) = reopenTop(e, dir, "9dim")
    check(top == "قدم" && learned.isEmpty, "guard: a Latin letter inside the word teaches nothing", "\(top) \(learned.map(\.word))")

    (t, e, dir) = learningTypist()
    t.type("9dim ")
    let later = Date().addingTimeInterval(300)
    t.composer.now = { later }
    place(t, at: 2); t.type("i"); t.key(Key.space)
    place(t, at: t.client.text.length); t.type("daba ")
    (top, learned) = reopenTop(e, dir, "9dim")
    check(top == "قدم", "guard: an edit five minutes later teaches nothing", "got «\(top)»")

    (t, e, dir) = learningTypist()
    Settings.learning = false
    e.setLearning(false)
    t.type("9dim ")
    place(t, at: 2); t.type("i"); t.key(Key.space)
    place(t, at: t.client.text.length); t.type("daba ")
    (top, learned) = reopenTop(e, dir, "9dim")
    check(top == "قدم" && learned.isEmpty, "guard: learning off teaches nothing")
    Settings.learning = true
}

do {   // weights: a plain Space is weak, an explicit pick (even of the first word) is learned
    var (t, e, dir) = learningTypist()
    t.type("salam ")
    var (_, learned) = reopenTop(e, dir, "salam")
    check(learned.isEmpty, "a plain Space is not a learned choice")

    (t, e, dir) = learningTypist()
    t.type("salam"); let first = t.composer.list.items[0].t
    t.key(Key.down); t.key(Key.up); t.key(Key.space)
    (_, learned) = reopenTop(e, dir, "salam")
    check(learned.contains { $0.latin == "salam" && $0.word == first }, "arrows then Space on the first word is an explicit pick")
}

do {   // forget one item, and everything
    let (t, e, dir) = learningTypist()
    t.type("9dim ")
    place(t, at: 2); t.type("i"); t.key(Key.space)
    place(t, at: t.client.text.length); t.type("daba ")
    e.close()
    let e2 = Engine(model: model, userDirectory: dir)
    check(e2.recent(5).contains { $0.word == "قديم" }, "learned before forgetting")
    e2.forgetItem(latin: "9dim", word: "قديم")
    check(!e2.recent(5).contains { $0.word == "قديم" }, "Forget this one removes it")
    var l = CandidateList(); for ch in "9dim" { l = e2.push(ch) }; e2.reset()
    check(l.items.first?.t == "قدم", "after forgetting, the engine's word is back")
    e2.forget()
    check(e2.recent(5).isEmpty, "Forget everything empties the list")
    e2.close()
}

// MARK: - A learned correction survives a restart of the process

do {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("kanmli-learn-\(getpid())")
    try? FileManager.default.removeItem(at: dir)
    func child(_ mode: String) -> String {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        p.arguments = [mode, dir.path]
        p.environment = ProcessInfo.processInfo.environment
        let out = Pipe()
        p.standardOutput = out
        do {
            try p.run()
        } catch {
            check(false, "child process \(mode) failed to start", "\(error)")
            return ""
        }
        p.waitUntilExit()
        check(p.terminationStatus == 0, "child process \(mode) exited 0", "status=\(p.terminationStatus)")
        return String(data: out.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    }
    let chosen = child("learn-1")
    let after = child("learn-2")
    check(!chosen.isEmpty && chosen == after, "a picked word survives a restart", "chose «\(chosen)», then got «\(after)»")
    try? FileManager.default.removeItem(at: dir)
    let edited = child("correct-1")
    let next = child("correct-2")
    check(edited == "قديم" && next == "قديم", "a word corrected inside the text survives a restart",
          "edited «\(edited)», then got «\(next)»")
    let fresh2 = fresh(KeyLayout.frenchPC)   // no learning dir: the default top word differs
    fresh2.type("salam ")
    check(fresh2.client.string.trimmingCharacters(in: .whitespaces) != chosen, "the correction was not the default anyway")
    try? FileManager.default.removeItem(at: dir)
}

// MARK: - Writing profiles, the base and the score

do {
    check(MenuText.score(ScoreTotals()) == "First choice right: no words yet (last 7 days)", "score line, no words yet")
    check(MenuText.score(ScoreTotals(committed: 40, kept: 37, picked: 2, corrected: 1))
          == "First choice right: 93% of 40 words (last 7 days)", "score line")
    check(MenuText.base(BaseInfo()) == "Base: none (Kanmli's own suggestions)", "base line, no base")
    check(MenuText.base(BaseInfo(name: "My writing", entries: 12, source: "own")) == "Base: “My writing”, 12 entries",
          "base line")
    check(MenuText.base(BaseInfo(name: "M", entries: 3, source: "bundled")).hasSuffix(", came with this copy"),
          "base line for a packaged base")

    // Type and correct through the real composer, save, then use the file as another person's base.
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("kanmli-profiles-\(UUID().uuidString)")
    let mine = root.appendingPathComponent("mine/user"), friend = root.appendingPathComponent("friend/user")
    Settings.learning = true
    let (c, e) = makeComposer(KeyLayout.frenchPC, userDir: mine)
    let t = Typist(composer: c, layout: c.layout!)
    t.type("9dim ")
    place(t, at: 2)
    t.type("i")
    t.key(Key.space)          // ي from the letter picker: قديم
    t.key(Key.right); t.key(Key.right); t.key(Key.right)
    t.type(" daba ")          // moving on settles the correction
    check(t.client.string.hasPrefix("قديم"), "precondition: the word was corrected in the text", "«\(t.client.string)»")
    check(e.score(days: 7).corrected == 1, "the score counts the correction", "\(e.score(days: 7))")
    let file = root.appendingPathComponent("My writing.kanmli")
    let listing = root.appendingPathComponent("My writing - listing.txt")
    let saved = e.saveProfile(to: file, listing: listing, name: "My writing")
    check(saved.ok && saved.chosen >= 1, "Save my writing writes the profile", "\(saved)")
    check(FileManager.default.fileExists(atPath: listing.path), "and the listing next to it")
    let text = (try? String(contentsOf: file, encoding: .utf8)) ?? ""
    check(text.contains("9dim\tقديم\tchosen"), "the correction is in the profile")
    e.close()

    let e2 = Engine(model: model, userDirectory: friend)
    check(e2.top("9dim") == "قدم" && !e2.baseInfo().isActive, "a fresh store starts with the engine's own word")
    let checked = e2.checkProfile(file)
    check(checked.ok && checked.name == "My writing" && checked.entries == saved.entries, "the profile reads back", "\(checked)")
    let loaded = e2.loadProfile(file, asBase: true)
    check(loaded.ok && e2.baseInfo().isActive && e2.baseInfo().entries == saved.entries, "loaded as the base", "\(loaded)")
    check(e2.top("9dim") == "قديم", "the base's word comes first")
    check(e2.recent(5).isEmpty, "the base is not shown as personal learning")
    e2.forget()
    check(e2.top("9dim") == "قديم", "Forget everything keeps the base")
    check(e2.removeBase() && e2.top("9dim") == "قدم", "Remove the base goes back to the engine's word")
    let backups = (try? FileManager.default.contentsOfDirectory(atPath: root.appendingPathComponent("friend/backups").path)) ?? []
    check(backups.count == 2, "a backup before loading and before removing", "\(backups)")
    e2.close()

    // A profile packaged inside the app is the base of a fresh install.
    let e3 = Engine(model: model, userDirectory: root.appendingPathComponent("packaged/user"))
    e3.setBundledBase(file)
    check(e3.baseInfo().source == "bundled" && e3.top("9dim") == "قديم", "a packaged profile is the base of a fresh install")
    e3.close()
    try? FileManager.default.removeItem(at: root)
}

// MARK: - The default word list and an earlier build's data

do {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("kanmli-words-\(UUID().uuidString)")
    try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    let list = root.appendingPathComponent("default-words.tsv")
    try? "latin\tarabic\tkind\tdialects\n9dim\tقديم\tword\tMAG\nblablaz\tبلابلاز\tname\tall\n"
        .write(to: list, atomically: true, encoding: .utf8)
    let e = Engine(model: model, userDirectory: root.appendingPathComponent("user"))
    check(e.top("9dim") == "قدم", "precondition: the engine's own word for 9dim")
    check(e.setDefaultWords(list) == 2 && e.defaultWordsInfo().words == 1 && e.defaultWordsInfo().names == 1,
          "the app loads a default word list", "\(e.defaultWordsInfo())")
    check(e.top("9dim") == "قديم" && e.top("blablaz") == "بلابلاز", "listed words come first in Darija")
    e.setDialect(.standard)
    check(e.top("9dim") != "قديم" && e.top("blablaz") == "بلابلاز", "a Darija row does not apply in standard Arabic")
    e.setDialect(.darija)
    check(e.setDefaultWords(nil) == 0 && e.top("9dim") == "قدم", "no list, no default words")
    e.close()
    try? FileManager.default.removeItem(at: root)
}

do {   // copying the folder of a build from before 0.4 (another name)
    let fm = FileManager.default
    let root = fm.temporaryDirectory.appendingPathComponent("kanmli-migrate-\(UUID().uuidString)")
    let old = root.appendingPathComponent("old"), new = root.appendingPathComponent("new")
    func write(_ rel: String, _ bytes: Int) {
        let u = old.appendingPathComponent(rel)
        try? fm.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
        fm.createFile(atPath: u.path, contents: Data((0..<bytes).map { UInt8($0 % 251) }))
    }
    write("user/journal.t3j", 3 * 128 + 50)   // three records and one being written
    write("user/score.tsv", 40)
    write("user/compact.lock", 4)
    write("user/base.tmp-kanmli", 10)
    write("backups/user-20261211-031256/journal.t3j", 256)
    func contents(_ dir: URL) -> [String: Data] {
        var out: [String: Data] = [:]
        for case let u as URL in fm.enumerator(at: dir, includingPropertiesForKeys: nil)! {
            if let d = fm.contents(atPath: u.path) { out[u.path.replacingOccurrences(of: dir.path, with: "")] = d }
        }
        return out
    }
    let before = contents(old)
    let n = (try? Migration.copyData(from: old, to: new)) ?? -1
    check(n == 3, "the learned words, the score and the backups are copied", "\(n)")
    let size = { (rel: String) in (try? fm.attributesOfItem(atPath: new.appendingPathComponent(rel).path)[.size] as? Int) ?? -1 }
    check(size("user/journal.t3j") == 384 && size("backups/user-20261211-031256/journal.t3j") == 256,
          "a journal record being written is cut from the copy")
    check(!fm.fileExists(atPath: new.appendingPathComponent("user/compact.lock").path)
          && !fm.fileExists(atPath: new.appendingPathComponent("user/base.tmp-kanmli").path), "locks and temporary files stay behind")
    check(contents(old) == before, "the old folder is left exactly as it was")
    check((try? Migration.copyData(from: old, to: new)) == 0, "the copy happens once")
    check(!fm.fileExists(atPath: root.appendingPathComponent(".new.copying").path), "nothing half-copied is left")
    try? fm.removeItem(at: root)

    let oldDomain = "kanmli.tests.old.\(getpid())", newSuite = "kanmli.tests.new.\(getpid())"
    CFPreferencesSetAppValue("profile" as CFString, 1 as CFNumber, oldDomain as CFString)
    CFPreferencesSetAppValue("letters" as CFString, "us" as CFString, oldDomain as CFString)
    CFPreferencesSetAppValue("lastLatinLayout" as CFString, "com.apple.keylayout.French-PC" as CFString, oldDomain as CFString)
    CFPreferencesAppSynchronize(oldDomain as CFString)
    let store = UserDefaults(suiteName: newSuite)!
    check(Migration.copySettings(from: oldDomain, to: store), "the earlier build's settings are copied")
    check(store.string(forKey: "dialect") == "standard" && store.string(forKey: "previousDialect") == "darija"
          && store.string(forKey: "letters") == "us" && store.string(forKey: "lastLatinLayout") == "com.apple.keylayout.French-PC",
          "its profile becomes the dialect, the letters layout carries over")
    check(!Migration.copySettings(from: oldDomain, to: store), "settings are copied once")
    UserDefaults().removePersistentDomain(forName: oldDomain)
    UserDefaults().removePersistentDomain(forName: newSuite)
}

// MARK: - Audit regression tests

do {   // raw_first: after choosing Latin (Esc), Space keeps Latin, ⌥1 picks first Arabic, arrows enter Arabic
    let (t, e, dir) = learningTypist()
    t.type("salam"); t.key(Key.escape)
    check(t.client.string == "salam", "Esc commits Latin")
    e.close()
    let e2 = Engine(model: model, userDirectory: dir)
    let c2 = Composer(engine: e2, display: MockDisplay())
    c2.activate()
    let t2 = Typist(composer: c2, layout: c2.layout!)
    t2.type("salam")
    check(t2.composer.list.rawIndex == 0, "raw_first puts RawLatin at index 0", "\(t2.composer.list.items.map { "\($0.k):\($0.t)" })")
    let firstArabic = t2.composer.list.choiceIndices.first.map { t2.composer.list.items[$0].t } ?? ""
    t2.key(Key.space)
    check(t2.client.string == "salam ", "raw_first: Space keeps Latin", "got «\(t2.client.string)»")
    // Re-trigger raw_first with Down then Space: Down moves from RawLatin (index 0) to first Arabic.
    t2.type("salam")
    check(t2.composer.list.rawIndex == 0, "raw_first still active after plain Space")
    t2.key(Key.down); t2.key(Key.space)
    check(t2.client.string == "salam " + firstArabic + " ", "raw_first: Down then Space picks first Arabic", "got «\(t2.client.string)»")
    // Re-commit Esc to re-activate raw_first, then test ⌥1 picks first Arabic choice, not RawLatin.
    t2.type("salam"); t2.key(Key.escape)
    t2.type("salam")
    check(t2.composer.list.rawIndex == 0, "raw_first active again after Esc")
    t2.key(18, option: true)
    check(t2.client.string.hasSuffix("salam" + firstArabic + " "), "raw_first: ⌥1 picks first Arabic candidate", "got «\(t2.client.string)»")
    // Confirm ⌥1 explicitly replaces RAW_LATIN as the sticky choice (disabling raw_first).
    t2.type("salam")
    check(t2.composer.list.rawIndex != 0 && t2.composer.list.items.first?.t == firstArabic,
          "raw_first cleared after explicit ⌥1 Arabic pick",
          "\(t2.composer.list.items.map { "\($0.k):\($0.t)" })")
    e2.close()
}

do {   // Moroccan ݣ (U+0763) recognized as Arabic letter; tatweel rejected
    check(isArabicLetter("ݣ"), "U+0763 (ݣ) is an Arabic letter")
    check(!isArabicLetter("ـ"), "tatweel (U+0640) is not an Arabic letter")
}

do {   // MenuText.score singular/plural and clamping
    check(MenuText.score(ScoreTotals(committed: 1, kept: 1, picked: 0, corrected: 0), days: 1)
          == "First choice right: 100% of 1 word (last 1 day)", "score singular")
    check(MenuText.score(ScoreTotals(committed: 2, kept: 5, picked: 0, corrected: 0))
          == "First choice right: 100% of 2 words (last 7 days)", "score clamped to 100%")
    check(MenuText.score(ScoreTotals(committed: 2, kept: -1, picked: 0, corrected: 0))
          == "First choice right: 0% of 2 words (last 7 days)", "score clamped to 0%")
}

do {   // deadKey and erased cleared on mouseDown / commitComposition / ⌘ shortcut
    let t = fresh(KeyLayout.frenchPC)
    t.key(33)   // French ^ dead key
    check(t.composer.layout?.hasPendingDeadKey == true, "dead key pending")
    t.composer.mouseDown()
    check(t.composer.layout?.hasPendingDeadKey == false, "mouseDown clears dead key")
    t.key(33)
    t.composer.commitComposition(client: t.client)
    check(t.composer.layout?.hasPendingDeadKey == false, "commitComposition clears dead key")
    t.key(33)
    t.press(KeyPress(keyCode: 1, command: true))
    check(t.composer.layout?.hasPendingDeadKey == false, "⌘ shortcut clears dead key")
}

do {   // settle does not merge two words across a deleted space; Joiner excluded from history
    let (t, _, _) = learningTypist()
    t.type("el yom ")
    check(!t.composer.history.contains { $0.word == "ال" }, "Joiner is not added to history", "\(t.composer.history.map(\.word))")

    let (t2, _, _) = learningTypist()
    t2.type("wach daba ")
    let beforeCount = t2.composer.history.count
    check(beforeCount == 2, "two words in history")
    let spacePos = (t2.client.string as NSString).range(of: " ").location
    t2.composer.mouseDown()
    t2.client.sel = NSRange(location: spacePos + 1, length: 0)
    t2.key(Key.delete)   // deletes space between wach and daba
    t2.composer.settle(client: t2.client)
    check(t2.composer.history.isEmpty, "deleting space between two recent words drops both instead of merging",
          "\(t2.composer.history.map(\.word))")
}

do {   // Migration: reject symlink old dir, reject new inside old, profile == 2 -> automatic, existing dialect doesn't block other keys
    let fm = FileManager.default
    let root = fm.temporaryDirectory.appendingPathComponent("kanmli-mig-sec-\(UUID().uuidString)")
    tempDirs.append(root)
    let realOld = root.appendingPathComponent("realOld")
    try? fm.createDirectory(at: realOld.appendingPathComponent("user"), withIntermediateDirectories: true)
    fm.createFile(atPath: realOld.appendingPathComponent("user/score.tsv").path, contents: Data("ok".utf8))
    let symOld = root.appendingPathComponent("symOld")
    try? fm.createSymbolicLink(at: symOld, withDestinationURL: realOld)
    let dst = root.appendingPathComponent("dst")
    check(((try? Migration.copyData(from: symOld, to: dst)) ?? -1) == 0 && !fm.fileExists(atPath: dst.path),
          "Migration refuses symlink old directory")
    let nested = realOld.appendingPathComponent("nested")
    check(((try? Migration.copyData(from: realOld, to: nested)) ?? -1) == 0 && !fm.fileExists(atPath: nested.path),
          "Migration refuses destination inside source")

    let oldDom = "kanmli.tests.old2.\(getpid())", newDom = "kanmli.tests.new2.\(getpid())"
    CFPreferencesSetAppValue("profile" as CFString, 2 as CFNumber, oldDom as CFString)
    CFPreferencesSetAppValue("letters" as CFString, "french" as CFString, oldDom as CFString)
    CFPreferencesAppSynchronize(oldDom as CFString)
    let st = UserDefaults(suiteName: newDom)!
    st.set("egyptian", forKey: "dialect")
    check(Migration.copySettings(from: oldDom, to: st), "existing dialect does not block copying remaining settings")
    check(st.string(forKey: "dialect") == "egyptian" && st.string(forKey: "letters") == "french",
          "existing dialect preserved and letters copied")
    UserDefaults().removePersistentDomain(forName: oldDom)
    UserDefaults().removePersistentDomain(forName: newDom)

    let oldDom3 = "kanmli.tests.old3.\(getpid())", newDom3 = "kanmli.tests.new3.\(getpid())"
    CFPreferencesSetAppValue("profile" as CFString, 2 as CFNumber, oldDom3 as CFString)
    CFPreferencesAppSynchronize(oldDom3 as CFString)
    let st3 = UserDefaults(suiteName: newDom3)!
    check(Migration.copySettings(from: oldDom3, to: st3) && st3.string(forKey: "dialect") == "automatic",
          "profile == 2 migrates to automatic")
    UserDefaults().removePersistentDomain(forName: oldDom3)
    UserDefaults().removePersistentDomain(forName: newDom3)
}

do {   // Function keys (F1, F2, F5, F12, Help, Clear) pass through when idle; dead key alone stays swallowed
    let fnKeys: [(String, UInt16)] = [
        ("F1", 122), ("F2", 120), ("F5", 96), ("F12", 111), ("Help", 114), ("Clear", 71),
    ]
    for layoutID in [KeyLayout.frenchPC, KeyLayout.us] {
        let name = layoutID == KeyLayout.frenchPC ? "French-PC" : "US"
        let t = fresh(layoutID)
        for (label, code) in fnKeys {
            check(!t.composer.handle(KeyPress(keyCode: code), client: t.client),
                  "\(name): \(label) (code \(code)) passes through to app when idle")
        }
    }
    let fr = fresh(KeyLayout.frenchPC)
    check(fr.composer.handle(KeyPress(keyCode: 33), client: fr.client)
          && fr.composer.layout?.hasPendingDeadKey == true,
          "French-PC: ^ dead key alone is still swallowed")
}

print("\(passed) passed, \(failed) failed")
cleanupAndExit(failed == 0 ? 0 : 1)
