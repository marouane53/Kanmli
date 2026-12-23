import Cocoa

/// What the composer needs from the app being typed into (an `IMKTextInput` in the input method,
/// a mock in the tests).
protocol TextClient: AnyObject {
    /// Insert `text`, replacing the marked (composing) text if there is any.
    func insert(_ text: String)
    /// Show `text` as marked text, replacing `range` if given, else the current marked text or selection.
    func setMarked(_ text: String, replacing range: NSRange?)
    func selectedRange() -> NSRange
    /// The text in `range` (clamped to the document where the app allows), nil if the app does not say.
    func text(in range: NSRange) -> String?
    /// The caret's line rectangle in screen coordinates (`.zero` if unknown).
    func caretRect() -> NSRect
}

protocol CandidateDisplay: AnyObject {
    func show(list: CandidateList, selected: Int, expanded: Bool, dialect: Dialect, caret: NSRect)
    func toast(_ text: String, dialect: Dialect, caret: NSRect)
    func hide()
}

/// One key press, as the composer sees it.
struct KeyPress {
    var keyCode: UInt16
    var shift = false
    var option = false
    var command = false
    var control = false
    var capsLock = false
    /// What macOS made of the key (used only when no Latin layout could be loaded).
    var characters: String? = nil
}

/// Virtual key codes (Carbon `kVK_*`). Positions, so the same on QWERTY and AZERTY.
enum Key {
    static let ret: UInt16 = 36, tab: UInt16 = 48, space: UInt16 = 49, delete: UInt16 = 51, escape: UInt16 = 53
    static let enter: UInt16 = 76, left: UInt16 = 123, right: UInt16 = 124, down: UInt16 = 125, up: UInt16 = 126
    static let pageUp: UInt16 = 116, pageDown: UInt16 = 121, home: UInt16 = 115, end: UInt16 = 119
    static let forwardDelete: UInt16 = 117
    static let d: UInt16 = 2
    /// The digit row, by key position.
    static let digitRow: [UInt16: Character] = [18: "1", 19: "2", 20: "3", 21: "4", 23: "5",
                                                22: "6", 26: "7", 28: "8", 25: "9", 29: "0"]
    /// Digit-row keys that are Arabizi letters (they give digits without Shift on AZERTY).
    static let arabiziDigits: Set<Character> = ["2", "3", "5", "6", "7", "8", "9"]
}

/// The word last committed, for Backspace re-edit (upstream docs/05 §1, docs/02 §12.2).
struct Anchor {
    let key: String
    let latin: String
    let word: String
    let rank: Int
    /// A space followed the word: the first Backspace lets the app delete it, the next one reopens.
    var trailingSpace: Bool
}

/// A word committed recently, so a correction made right after it can be learned.
/// Kept in memory only, never stored or logged.
struct Recent {
    let key: String
    /// The word as it was committed.
    var original: String
    /// The word as it is now in the text (after edits inside it).
    var word: String
    /// UTF-16 offset of its first character.
    var start: Int
    let time: Date
    var editedAt: Date?
    var length: Int { (word as NSString).length }
}

/// Arabic letters (and the marks that sit on them, including Arabic Supplement such as Moroccan ݣ).
func isArabicLetter(_ c: Character) -> Bool {
    c.unicodeScalars.allSatisfy { s in
        (0x0621...0x063A).contains(s.value) || (0x0641...0x064A).contains(s.value)
            || (0x064B...0x0655).contains(s.value) || s.value == 0x0670
            || (0x0671...0x06D3).contains(s.value) || (0x0750...0x077F).contains(s.value)
    }
}

/// The typing logic of Kanmli: keys in, marked text, candidate panel and committed text out.
final class Composer {
    let engine: Engine
    let display: CandidateDisplay
    /// The Latin layout letters come from; reloaded by `reloadLayout()`.
    private(set) var layout: KeyLayout?

    private(set) var list = CandidateList()
    private(set) var selected = 0
    private(set) var expanded = false
    private(set) var anchor: Anchor?
    /// The text just before the caret is Arabic (so `,` `;` `?` become `،` `؛` `؟`).
    private(set) var lastArabic = false

    // Learning from the final word (memory only).
    private(set) var history: [Recent] = []
    /// The arrow keys moved the highlight: Space is then an explicit pick, even of the first word.
    private var navigated = false
    /// Typing 1–2 Latin characters touching an Arabic word: the list offers letters, not words.
    private(set) var letterMode = false
    private var letterPos = 1
    /// The word reopened with Backspace, and a reopened word erased to nothing (waiting for a retype).
    private var reopened: Recent?
    private var erased: Recent?
    /// A document offset to re-read at the next event (after an edit inside a word).
    private var pendingCheck: Int?
    /// Right after a joiner (ال, و): the next word attaches, no letter mode.
    private var joinerEnd: Int?
    /// How long and how many words a correction may follow its word.
    static let window: TimeInterval = 120
    static let historySize = 8
    var now: () -> Date = Date.init

    var composing: Bool { !list.isEmpty }
    private var choiceIndices: [Int] { list.choiceIndices }

    init(engine: Engine, display: CandidateDisplay) {
        self.engine = engine
        self.display = display
        reloadLayout()
    }

    /// Load the letters layout chosen in Settings (never an Arabic layout: `KeyLayout` refuses those).
    func reloadLayout() {
        let id = Settings.lettersLayoutID()
        layout = KeyLayout(id: id) ?? KeyLayout(id: KeyLayout.us)
    }

    // MARK: - Session

    func activate() {
        reset()
        engine.clearContext()
        reloadLayout()
    }

    func deactivate(client: TextClient) {
        if composing { commit(.enter, client: client) }
        settle(client: client)
        finalize()
        reset()
        display.hide()
    }

    /// The app ends the composition (click elsewhere, focus change): keep the highlighted word.
    func commitComposition(client: TextClient) {
        if composing { commit(.enter, client: client) }
        settle(client: client)
        anchor = nil
        joinerEnd = nil
        erased = nil
        layout?.clearDeadKey()
        display.hide()
    }

    func mouseDown() {
        anchor = nil
        joinerEnd = nil
        erased = nil
        layout?.clearDeadKey()
    }

    private func reset() {
        engine.reset()
        list = CandidateList()
        selected = 0
        expanded = false
        anchor = nil
        lastArabic = false
        letterMode = false
        navigated = false
        reopened = nil
        erased = nil
        pendingCheck = nil
        joinerEnd = nil
        history.removeAll()
        layout?.clearDeadKey()
    }

    // MARK: - Keys

    /// Returns true when the key was used; false lets the app handle it as usual.
    func handle(_ k: KeyPress, client: TextClient) -> Bool {
        settle(client: client)
        var code = k.keyCode
        if layout == nil {   // no layout data: fall back on the characters macOS sent
            switch k.characters {
            case " ": code = Key.space
            case "\r", "\u{3}": if code != Key.enter { code = Key.ret }
            case "\u{1b}": code = Key.escape
            case "\u{7f}", "\u{8}": code = Key.delete
            default: break
            }
        }

        // ⌃⇧D: switch between the last two dialects used.
        if k.control && k.shift && !k.command && !k.option && code == Key.d {
            switchDialect(client: client)
            return true
        }

        // ⌥1…⌥9: choose an Arabic candidate (never Shift+Option, which types symbols on AZERTY).
        if composing && k.option && !k.shift && !k.command && !k.control,
           let digit = Key.digitRow[code], digit != "0",
           let n = digit.wholeNumberValue, n - 1 < choiceIndices.count {
            selected = choiceIndices[n - 1]
            commit(.pick, client: client)
            return true
        }

        // Shortcuts (⌘S, ⌃A…): keep the word, then let the app have the key.
        if k.command || k.control {
            if composing { commit(.enter, client: client) }
            anchor = nil
            erased = nil
            layout?.clearDeadKey()
            return false
        }

        return composing ? handleComposing(k, code: code, client: client)
                         : handleIdle(k, code: code, client: client)
    }

    /// The character for `k` in the letters layout, with the AZERTY digit-row rule applied.
    /// nil: nothing to type (a dead key is waiting, or the key gives no character).
    func character(for k: KeyPress) -> String? {
        let typed: String
        if let layout {
            typed = layout.translate(keyCode: k.keyCode, shift: k.shift, option: k.option, capsLock: k.capsLock)
        } else {
            typed = k.characters ?? ""
        }
        if let digit = digitRow(k, typed: typed) { layout?.clearDeadKey(); return digit }
        if typed.isEmpty { return nil }
        if typed.unicodeScalars.allSatisfy({ $0.value < 0x20 || $0.value == 0x7f }) { return nil }
        return typed
    }

    /// AZERTY digit row (setting "automatic"; nothing changes on layouts whose digit row gives digits):
    /// - without Shift, the keys of 2 3 5 6 7 8 9 give the digit (at the start of a word and inside one);
    /// - with Shift they give the layout's unshifted character (é " ( - è _ ç), which would otherwise be
    ///   out of reach; the digit is already on the key without Shift;
    /// - the keys of 1 and 0 keep their characters (& à) except inside a number;
    /// - the key of 4 stays the apostrophe (`3'`, `7'`), except inside a number of two or more digits
    ///   or after a digit other than 3 and 7.
    func digitRow(_ k: KeyPress, typed: String) -> String? {
        guard Settings.digitRow == .automatic, !k.option, let digit = Key.digitRow[k.keyCode], let layout else { return nil }
        let unshifted = layout.peek(keyCode: k.keyCode)
        guard !(unshifted.count == 1 && unshifted.first!.isNumber) else { return nil }   // QWERTY: nothing to do
        if k.shift {
            return Key.arabiziDigits.contains(digit) ? unshifted : nil
        }
        let raw = list.raw
        let inNumber = composing && !raw.isEmpty && raw.allSatisfy { $0.isASCII && $0.isNumber }
        switch digit {
        case "1", "0":
            return inNumber ? String(digit) : nil
        case "4":
            if inNumber && (raw.count >= 2 || !"37".contains(raw.last!)) { return "4" }
            return nil
        default:
            return String(digit)
        }
    }

    private func isWordStart(_ c: Character) -> Bool {
        (c.isLetter && c.unicodeScalars.allSatisfy { $0.value < 0x250 }) || (c.isASCII && c.isNumber)
    }

    private func handleIdle(_ k: KeyPress, code: UInt16, client: TextClient) -> Bool {
        if code == Key.delete {
            layout?.clearDeadKey()
            if var a = anchor, a.trailingSpace {   // first Backspace after a word: the app deletes the space
                a.trailingSpace = false
                anchor = a
                let loc = client.selectedRange().location
                if loc != NSNotFound && loc > 0 {
                    shiftHistory(from: loc - 1, by: -1, inside: true)
                }
                return false
            }
            if reopenAfterBackspace(client: client) { return true }
            noteHostEdit(client: client, backward: true)
            return false
        }
        if code == Key.forwardDelete {
            noteHostEdit(client: client, backward: false)
        }
        anchor = nil
        switch code {
        case Key.space, Key.ret, Key.enter, Key.tab, Key.escape, Key.left, Key.right, Key.up, Key.down,
             Key.pageUp, Key.pageDown, Key.home, Key.end, Key.forwardDelete:
            layout?.clearDeadKey()
            joinerEnd = nil
            erased = nil
            return false
        default:
            break
        }
        guard let s = character(for: k) else { return layout?.hasPendingDeadKey ?? false }   // dead key pending: swallow it
        if s.count == 1, let c = s.first, !k.option, isWordStart(c) {
            let touching = touchingArabic(client: client)
            let l = engine.push(c)
            if l.accepted && !l.isEmpty {
                letterMode = touching != nil
                letterPos = touching ?? 1
                navigated = false
                show(l, client: client)
                return true
            }
        }
        erased = nil
        // Not the start of a word: type the character ourselves, so it follows the letters layout.
        if lastArabic && s.count == 1 && ",;?".contains(s) {
            client.insert(String(Engine.arabicPunctuation(s.first!)))
        } else {
            client.insert(s)
            if s.contains(where: { $0.isLetter || $0.isNumber }) { lastArabic = false }
        }
        return true
    }

    /// The list for the engine's list `l`: letters while 1–2 characters touch an Arabic word, else words.
    private func show(_ l: CandidateList, client: TextClient) {
        if letterMode && l.raw.count > 2 { letterMode = false }
        if letterMode {
            let letters = engine.letters(l.raw, pos: letterPos)
            var ll = l
            ll.items = letters.map { CandidateList.Item(t: $0, k: "Letter") } + [CandidateList.Item(t: l.raw, k: "RawLatin")]
            list = ll
        } else {
            list = l
        }
        selected = 0
        expanded = false
        updateComposition(client: client)
    }

    private func handleComposing(_ k: KeyPress, code: UInt16, client: TextClient) -> Bool {
        switch code {
        case Key.space:
            commit(k.shift ? .rawSpace : .space, client: client)
            return true
        case Key.ret, Key.enter:
            commit(.enter, client: client)
            return true
        case Key.escape:
            commit(.raw, client: client)
            return true
        case Key.delete:
            let l = engine.pop()
            if l.isEmpty {
                list = CandidateList()
                client.setMarked("", replacing: nil)
                display.hide()
                letterMode = false
                if let r = reopened {   // a reopened word erased: wait for its retyped spelling
                    erased = Recent(key: r.key, original: r.original, word: r.word, start: r.start,
                                    time: now(), editedAt: nil)
                    reopened = nil
                }
            } else {
                show(l, client: client)
            }
            return true
        case Key.down, Key.pageDown:
            move(code == Key.pageDown ? Settings.collapsedCount : 1, client: client)
            return true
        case Key.up, Key.pageUp:
            move(code == Key.pageUp ? -Settings.collapsedCount : -1, client: client)
            return true
        case Key.tab:
            move(k.shift ? -1 : 1, client: client)
            return true
        case Key.left, Key.right, Key.home, Key.end:
            commit(.enter, client: client)
            return false
        case Key.forwardDelete:
            commit(.enter, client: client)
            noteHostEdit(client: client, backward: false)
            return false
        default:
            break
        }

        guard let s = character(for: k) else { return true }
        if s.count == 1, let c = s.first, !k.option {
            let l = engine.push(c)
            if l.accepted {
                if !l.isEmpty { show(l, client: client) }
                return true
            }
        }
        // Not part of a word (punctuation, symbol): keep the highlighted word, then the character.
        let before = lastArabic
        let r = commit(.punct, client: client)
        let arabic = r.arabic || (r.kind == "Number" && before)
        let out = arabic && s.count == 1 ? String(Engine.arabicPunctuation(s.first!)) : s
        client.insert(out)
        let loc = client.selectedRange().location
        let outLen = (out as NSString).length
        if loc != NSNotFound && loc >= outLen {
            shiftHistory(from: loc - outLen, by: outLen)
        }
        lastArabic = arabic
        anchor = nil
        return true
    }

    private func move(_ delta: Int, client: TextClient) {
        let choices = choiceIndices
        guard !choices.isEmpty else { return }
        navigated = true
        let pos: Int
        if let cur = choices.firstIndex(of: selected) {
            if delta == 1 || delta == -1 {
                pos = (cur + delta + choices.count) % choices.count   // wrap
            } else {
                pos = min(max(0, cur + delta), choices.count - 1)
            }
        } else {
            // Currently on raw_first: Down enters the first Arabic choice, Up wraps to the last.
            pos = delta < 0 ? choices.count - 1 : 0
        }
        if !expanded && (delta > 1 || pos >= Settings.collapsedCount) { expanded = true }
        selected = choices[pos]
        if pos >= Settings.collapsedCount { expanded = true }   // keep the highlight visible
        showPanel(client: client)
    }

    // MARK: - Composition

    private func updateComposition(client: TextClient) {
        client.setMarked(list.raw, replacing: nil)
        showPanel(client: client)
    }

    private func showPanel(client: TextClient) {
        display.show(list: list, selected: selected, expanded: expanded, dialect: Settings.dialect,
                     caret: client.caretRect())
    }

    @discardableResult
    func commit(_ how: CommitHow, client: TextClient) -> CommitResult {
        if letterMode { return commitLetter(how, client: client) }
        let before = lastArabic
        let explicitHow: CommitHow = (how == .space && navigated) ? .pick : how
        let r = engine.commit(index: selected, how: explicitHow)
        client.insert(r.t + (r.space ? " " : ""))
        let inserted = ((r.t + (r.space ? " " : "")) as NSString).length
        if r.kind == "Joiner" || how == .punct || r.t.isEmpty {
            anchor = nil
        } else {
            anchor = Anchor(key: r.key, latin: r.latin, word: r.t, rank: r.rank, trailingSpace: r.space)
        }
        lastArabic = r.arabic || (r.kind == "Number" && before)
        list = CandidateList()
        selected = 0
        expanded = false
        navigated = false
        display.hide()
        noteCommit(r, inserted: inserted, client: client)
        return r
    }

    /// Letter mode: insert the chosen letter (or the Latin with Esc), no space, nothing learned as a word.
    private func commitLetter(_ how: CommitHow, client: TextClient) -> CommitResult {
        let raw = list.raw
        let text: String
        switch how {
        case .raw: text = raw
        case .rawSpace: text = raw + " "
        default:
            let choices = choiceIndices
            text = (selected < list.items.count && !list.items[selected].isRawLatin)
                ? list.items[selected].t
                : (choices.first.map { list.items[$0].t } ?? raw)
        }
        engine.reset()
        client.insert(text)
        list = CandidateList()
        selected = 0
        expanded = false
        navigated = false
        letterMode = false
        anchor = nil
        display.hide()
        let caret = client.selectedRange().location
        if caret != NSNotFound {
            let n = (text as NSString).length
            if caret >= n {
                shiftHistory(from: caret - n, by: n, inside: true)
            }
            pendingCheck = caret
        }
        return CommitResult(t: text, space: false, latin: raw, key: "", weak: false, rank: selected,
                            arabic: text.contains(where: isArabicLetter), kind: "Letter")
    }

    /// A row clicked in the panel (`index` is into the full `list.items`).
    func pick(_ index: Int, client: TextClient) {
        guard composing, choiceIndices.contains(index) else { return }
        selected = index
        commit(.pick, client: client)
    }

    /// Backspace with nothing being typed. Right after a commit it brings the word back with its list,
    /// if the app lets us read and replace the text before the caret; otherwise the app deletes as usual.
    private func reopenAfterBackspace(client: TextClient) -> Bool {
        guard let a = anchor else { return false }
        anchor = nil
        let caret = client.selectedRange()
        let n = (a.word as NSString).length
        guard caret.location != NSNotFound, caret.length == 0, caret.location >= n else { return false }
        let range = NSRange(location: caret.location - n, length: n)
        guard let before = client.text(in: range), before == a.word else { return false }
        let l = engine.reopen(latin: a.latin, rank: a.rank)
        guard !l.isEmpty else { return false }
        // The word is open again: its weak vote is cancelled, and what replaces it is a correction.
        engine.cancelWeak(key: a.key, word: a.word)
        if let i = history.lastIndex(where: { $0.start == range.location && $0.word == a.word }) {
            reopened = history.remove(at: i)
        } else {
            reopened = Recent(key: a.key, original: a.word, word: a.word, start: range.location, time: now(), editedAt: nil)
        }
        list = l
        selected = l.sel
        expanded = selected >= Settings.collapsedCount
        navigated = false
        client.setMarked(l.raw, replacing: range)
        showPanel(client: client)
        return true
    }

    // MARK: - Learning from the final word

    /// After a word commit: learn a correction if this word replaced a recent one, then remember it.
    private func noteCommit(_ r: CommitResult, inserted: Int, client: TextClient) {
        let caret = client.selectedRange().location
        let start = caret == NSNotFound ? NSNotFound : caret - inserted
        let wasReopened = reopened, wasErased = erased
        reopened = nil
        erased = nil
        joinerEnd = r.kind == "Joiner" ? caret : nil
        guard start != NSNotFound, start >= 0 else { return }
        // Route a: the reopened word was re-chosen or retyped.
        if let o = wasReopened, r.arabic, r.t != o.word {
            engine.correct(key: o.key, wrong: o.word, final: r.t)
        }
        // Route c: a reopened word was erased and a new spelling typed in its place.
        if let e = wasErased, r.arabic, start == e.start, now().timeIntervalSince(e.time) <= Self.window {
            engine.correct(key: e.key, wrong: e.word, final: r.t)
        }
        // Route c': a recent word was selected and typed over (it is no longer after the new word).
        if wasReopened == nil, wasErased == nil, r.arabic,
           let i = history.lastIndex(where: { $0.start == start && now().timeIntervalSince($0.time) <= Self.window }) {
            let old = history[i]
            let after = client.text(in: NSRange(location: caret, length: old.length)) ?? old.word
            if after != old.word {
                engine.correct(key: old.key, wrong: old.word, final: r.t)
                history.remove(at: i)
            }
        }
        shiftHistory(from: start, by: inserted)
        finalize()
        if r.arabic && !r.key.isEmpty && r.kind != "Joiner" && r.kind != "Laughter" {
            history.append(Recent(key: r.key, original: r.t, word: r.t, start: start, time: now(), editedAt: nil))
        }
        prune()
    }

    /// Text was inserted (or removed, negative `by`) at `from`: words after it move.
    private func shiftHistory(from: Int, by: Int, inside: Bool = false) {
        guard by != 0 else { return }
        for i in history.indices where history[i].start > from || (!inside && history[i].start == from && by > 0) {
            history[i].start += by
        }
    }

    /// The app is about to delete a character next to the caret: re-read that word at the next event.
    private func noteHostEdit(client: TextClient, backward: Bool) {
        let caret = client.selectedRange()
        guard caret.location != NSNotFound, caret.length == 0 else { return }
        let at = backward ? caret.location - 1 : caret.location
        guard at >= 0 else { return }
        shiftHistory(from: at, by: -1, inside: true)
        pendingCheck = at
    }

    /// Re-read the word around a pending edit; if it is a recent word, note its new form.
    /// Does not merge two distinct words together across a deleted space.
    func settle(client: TextClient) {
        guard let at = pendingCheck else { return }
        pendingCheck = nil
        guard let (start, word) = wordAround(client: client, at: at), !word.isEmpty else { return }
        let end = start + (word as NSString).length
        guard let i = history.lastIndex(where: { $0.start <= at && at <= $0.start + $0.length }) else { return }
        // If another recent word overlaps the resulting span, a space between two words was deleted.
        let mergesAnother = history.indices.contains { j in
            j != i && history[j].start < end && start < history[j].start + history[j].length
        }
        if mergesAnother {
            history.removeAll { $0.start < end && start < $0.start + $0.length }
            return
        }
        if history[i].word != word {
            history[i].word = word
            history[i].start = start
            history[i].editedAt = now()
        }
    }

    /// Learn the corrections of words edited in place (route b): called when the next word is committed
    /// and when typing ends here.
    private func finalize() {
        for i in history.indices {
            let e = history[i]
            guard e.word != e.original, let at = e.editedAt else { continue }
            if at.timeIntervalSince(e.time) <= Self.window {
                engine.correct(key: e.key, wrong: e.original, final: e.word)
            }
            history[i].original = e.word
        }
    }

    private func prune() {
        let t = now()
        history.removeAll { t.timeIntervalSince($0.time) > Self.window }
        if history.count > Self.historySize { history.removeFirst(history.count - Self.historySize) }
    }

    /// The Arabic word around offset `at` (start offset, text), read from the app; nil if it does not say.
    private func wordAround(client: TextClient, at: Int) -> (Int, String)? {
        let back = min(at, 40)
        guard let before = back == 0 ? "" : client.text(in: NSRange(location: at - back, length: back)) else { return nil }
        let after = client.text(in: NSRange(location: at, length: 40)) ?? ""
        // The whole token, Latin letters and digits included, so an edit that leaves Latin inside an
        // Arabic word is seen as such (and not learned).
        let inWord: (Character) -> Bool = { isArabicLetter($0) || $0.isLetter || $0.isNumber }
        let left = String(before.reversed().prefix(while: inWord).reversed())
        let right = String(after.prefix(while: inWord))
        return (at - (left as NSString).length, left + right)
    }

    /// 0 / 1 / 2 when an Arabic letter touches the caret after it / on both sides / before it; nil if
    /// none (or right after a joiner, whose next word attaches).
    private func touchingArabic(client: TextClient) -> Int? {
        let caret = client.selectedRange()
        guard caret.location != NSNotFound, caret.length == 0, joinerEnd != caret.location else { return nil }
        let before = caret.location > 0
            ? client.text(in: NSRange(location: max(0, caret.location - 2), length: min(2, caret.location)))
            : nil
        let after = client.text(in: NSRange(location: caret.location, length: 2))
        let b = before?.last.map(isArabicLetter) ?? false
        let a = after?.first.map(isArabicLetter) ?? false
        switch (b, a) {
        case (true, true): return 1
        case (false, true): return 0
        case (true, false): return 2
        default: return nil
        }
    }

    // MARK: - Dialect

    /// Choose a dialect (from the menu); the one it replaces becomes the other end of ⌃⇧D.
    func setDialect(_ d: Dialect) {
        Settings.choose(d)
        engine.setDialect(Settings.dialect)
    }

    /// ⌃⇧D: switch between the last two dialects used.
    func switchDialect(client: TextClient) {
        setDialect(Settings.previousDialect)
        if composing {
            if !letterMode { list = engine.current() }
            selected = list.items.first?.isRawLatin == true ? 0 : (choiceIndices.first ?? 0)
            expanded = false
            showPanel(client: client)
        } else {
            let d = Settings.dialect
            display.toast("\(d.arabicLabel) · \(d.label)", dialect: d, caret: client.caretRect())
        }
    }
}
