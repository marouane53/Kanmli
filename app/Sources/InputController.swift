import Cocoa
import Carbon
import InputMethodKit
import UniformTypeIdentifiers

/// `TextClient` over the app being typed into.
private final class IMKClient: TextClient {
    let c: IMKTextInput & NSObjectProtocol
    init(_ c: IMKTextInput & NSObjectProtocol) { self.c = c }
    private var none: NSRange { NSRange(location: NSNotFound, length: 0) }

    func insert(_ text: String) {
        c.insertText(text, replacementRange: none)
    }

    func setMarked(_ text: String, replacing range: NSRange?) {
        let marked = NSAttributedString(string: text, attributes: [.underlineStyle: NSUnderlineStyle.single.rawValue])
        c.setMarkedText(marked, selectionRange: NSRange(location: (text as NSString).length, length: 0),
                        replacementRange: range ?? none)
    }

    func selectedRange() -> NSRange { c.selectedRange() }

    func text(in range: NSRange) -> String? {
        // Some apps refuse a range that runs past the end of the text: then try what is left of it.
        if let t = c.attributedSubstring(from: range)?.string { return t }
        let total = c.length()
        guard range.location <= total else { return nil }
        let r = NSRange(location: range.location, length: min(range.length, total - range.location))
        return r.length == 0 ? "" : c.attributedSubstring(from: r)?.string
    }

    func caretRect() -> NSRect {
        var rect = NSRect.zero
        _ = c.attributes(forCharacterIndex: 0, lineHeightRectangle: &rect)
        if rect == .zero {
            let p = NSEvent.mouseLocation
            rect = NSRect(x: p.x, y: p.y - 20, width: 1, height: 20)
        }
        return rect
    }
}

extension CandidatePanel: CandidateDisplay {}

@objc(KanmliInputController)
final class KanmliInputController: IMKInputController {
    private lazy var composer = Composer(engine: .shared, display: CandidatePanel.shared)

    private func client(_ sender: Any?) -> IMKClient? {
        (sender as? (IMKTextInput & NSObjectProtocol)).map(IMKClient.init)
    }

    override func activateServer(_ sender: Any!) {
        super.activateServer(sender)
        composer.activate()
        Engine.shared.updateTimeZone()
        // Ask macOS for the same Latin layout we translate keys with (we do not rely on it).
        (sender as? IMKTextInput)?.overrideKeyboard(withKeyboardNamed: composer.layout?.id ?? KeyLayout.us)
        CandidatePanel.shared.onPick = { [weak self] i in
            guard let self, let c = self.client(self.client()) else { return }
            self.composer.pick(i, client: c)
        }
        Settings.log("activate layout=\(composer.layout?.id ?? "none")")
    }

    override func deactivateServer(_ sender: Any!) {
        CandidatePanel.shared.onPick = nil
        if let c = client(sender) { composer.deactivate(client: c) }
        CandidatePanel.shared.hide()
        Engine.shared.flush()
        super.deactivateServer(sender)
    }

    override func commitComposition(_ sender: Any!) {
        if let c = client(sender) { composer.commitComposition(client: c) }
    }

    override func recognizedEvents(_ sender: Any!) -> Int {
        Int(NSEvent.EventTypeMask([.keyDown, .leftMouseDown, .rightMouseDown]).rawValue)
    }

    override func handle(_ event: NSEvent!, client sender: Any!) -> Bool {
        guard let event, let c = client(sender), Engine.shared.isReady else { return false }
        if event.type == .leftMouseDown || event.type == .rightMouseDown {
            composer.mouseDown()
            return false
        }
        guard event.type == .keyDown else { return false }
        // Never compose or log during macOS Secure Event Input (password fields, sudo prompts).
        if IsSecureEventInputEnabled() { return false }
        let f = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let k = KeyPress(keyCode: event.keyCode, shift: f.contains(.shift), option: f.contains(.option),
                         command: f.contains(.command), control: f.contains(.control),
                         capsLock: f.contains(.capsLock), characters: event.characters)
        Settings.log("key code=\(k.keyCode) flags=\(f.rawValue) composing=\(composer.composing)")
        return composer.handle(k, client: c)
    }

    // MARK: - Menu (the keyboard menu in the menu bar, while Kanmli is selected)

    override func menu() -> NSMenu! {
        let m = NSMenu(title: "Kanmli")
        func item(_ title: String, _ tag: Int, on: Bool = false, key: String = "",
                  mods: NSEvent.ModifierFlags = []) -> NSMenuItem {
            let i = NSMenuItem(title: title, action: #selector(menuAction(_:)), keyEquivalent: key)
            i.tag = tag
            i.target = self
            i.state = on ? .on : .off
            i.keyEquivalentModifierMask = mods
            return i
        }
        func info(_ title: String) -> NSMenuItem {
            let i = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            i.isEnabled = false
            return i
        }
        // Dialect: ⌃⇧D switches to the one used before (its item shows the shortcut).
        m.addItem(info("Dialect"))
        let (current, previous) = (Settings.dialect, Settings.previousDialect)
        for d in Dialect.menuOrder {
            m.addItem(item("\(d.name) — \(d.arabicLabel)", Self.dialectTag + Int(d.rawValue), on: d == current,
                           key: d == previous ? "d" : "", mods: [.control, .shift]))
        }
        m.addItem(info(MenuText.untunedDialects))
        m.addItem(.separator())
        let letters = Settings.letters
        let followName = (Settings.lastLatinLayout ?? KeyLayout.currentLatinLayout()).flatMap { KeyLayout(id: $0)?.name } ?? "?"
        m.addItem(item("Letters: French (AZERTY)", 10, on: letters == .french))
        m.addItem(item("Letters: US (QWERTY)", 11, on: letters == .us))
        m.addItem(item("Letters: follow my last Latin keyboard (\(followName))", 12, on: letters == .follow))
        m.addItem(item("Digit row gives 2 3 5 6 7 8 9 without Shift", 5, on: Settings.digitRow == .automatic))
        m.addItem(.separator())
        m.addItem(item("Learn from my choices", 3, on: Settings.learning))
        m.addItem(item("Recently learned…", 8))
        m.addItem(item("Forget everything I learned…", 4))
        m.addItem(.separator())
        let base = Engine.shared.baseInfo()
        m.addItem(info(MenuText.score(Engine.shared.score(days: 7))))
        m.addItem(info(MenuText.base(base)))
        m.addItem(item("Save my writing…", 20))
        m.addItem(item("Use my writing as the base…", 21))
        m.addItem(item("Load a writing profile…", 22))
        if base.isActive { m.addItem(item("Remove the base…", 23)) }
        m.addItem(.separator())
        m.addItem(item("Dark candidate window", 6, on: Settings.theme == .dark))
        m.addItem(.separator())
        m.addItem(item("About Kanmli", 7))
        return m
    }

    /// Menu tags of the dialects: this plus `Dialect.rawValue`.
    static let dialectTag = 30

    @objc func menuAction(_ sender: Any?) {
        let item = (sender as? NSMenuItem)
            ?? ((sender as? [String: Any])?[kIMKCommandMenuItemName as String] as? NSMenuItem)
            ?? ((sender as? NSDictionary)?[kIMKCommandMenuItemName] as? NSMenuItem)
        guard let tag = item?.tag else { return }
        if tag >= Self.dialectTag, let d = Dialect(rawValue: UInt32(tag - Self.dialectTag)) {
            composer.setDialect(d)
            return
        }
        switch tag {
        case 3:
            Settings.learning.toggle()
            Engine.shared.setLearning(Settings.learning)
        case 4: confirmForget()
        case 5: Settings.digitRow = Settings.digitRow == .automatic ? .off : .automatic
        case 6: Settings.theme = Settings.theme == .dark ? .light : .dark
        case 7: showAbout()
        case 8: showRecentlyLearned()
        case 20: saveWriting()
        case 21: useWritingAsBase()
        case 22: loadWritingProfile()
        case 23: removeBase()
        case 10, 11, 12:
            Settings.letters = tag == 10 ? .french : tag == 11 ? .us : .follow
            composer.reloadLayout()
            client()?.overrideKeyboard(withKeyboardNamed: composer.layout?.id ?? KeyLayout.us)
        default: break
        }
    }

    private func confirmForget() {
        NSApp.activate(ignoringOtherApps: true)
        let a = NSAlert()
        a.messageText = "Forget everything Kanmli learned?"
        a.informativeText = "Your corrections and preferred words are deleted from this Mac. This cannot be undone. The base and the default word list stay."
        a.addButton(withTitle: "Forget Everything")
        a.addButton(withTitle: "Cancel")
        a.alertStyle = .warning
        if a.runModal() == .alertFirstButtonReturn { Engine.shared.forget() }
    }

    /// The most recent things Kanmli learned, with a way to remove one.
    private func showRecentlyLearned() {
        NSApp.activate(ignoringOtherApps: true)
        let items = Engine.shared.recent(20)
        let a = NSAlert()
        a.messageText = "Recently learned"
        guard !items.isEmpty else {
            a.informativeText = "Nothing learned yet. Words you pick from the list or correct afterwards appear here."
            a.runModal()
            return
        }
        a.informativeText = "Typing the Latin on the left now gives the word on the right first. Choose one to forget it."
        let popup = NSPopUpButton(frame: NSRect(x: 0, y: 0, width: 320, height: 26), pullsDown: false)
        for it in items {
            popup.addItem(withTitle: "\(it.latin)  →  \(it.raw ? "(keep the Latin)" : it.word)")
        }
        a.accessoryView = popup
        a.addButton(withTitle: "Close")
        a.addButton(withTitle: "Forget This One")
        if a.runModal() == .alertSecondButtonReturn {
            let idx = popup.indexOfSelectedItem
            if idx >= 0, idx < items.count {
                let it = items[idx]
                Engine.shared.forgetItem(latin: it.latin, word: it.raw ? "" : it.word)
            }
        }
    }

    // MARK: - Writing profiles

    private static let profileType = UTType(filenameExtension: Engine.profileExtension, conformingTo: .plainText) ?? .plainText
    /// Profiles saved by version 0.3 (`.lyprofile`) open too.
    private static let profileTypeV03 = UTType(filenameExtension: "lyprofile", conformingTo: .plainText) ?? .plainText

    private func errorMessage(_ err: String, fallback: String) -> String {
        guard !err.isEmpty else { return fallback }
        return err.prefix(1).uppercased() + err.dropFirst() + "."
    }

    private func alert(_ title: String, _ text: String, _ buttons: [String] = ["OK"]) -> NSApplication.ModalResponse {
        NSApp.activate(ignoringOtherApps: true)
        let a = NSAlert()
        a.messageText = title
        a.informativeText = text
        for b in buttons { a.addButton(withTitle: b) }
        return a.runModal()
    }

    /// "Save my writing…": the profile file and, next to it, a listing to read before sharing.
    private func saveWriting() {
        NSApp.activate(ignoringOtherApps: true)
        let panel = NSSavePanel()
        panel.title = "Save my writing"
        panel.message = "What Kanmli learned from you that differs from its own suggestions, and a listing to read before you share it."
        panel.nameFieldStringValue = "My writing.\(Engine.profileExtension)"
        panel.allowedContentTypes = [Self.profileType]
        panel.directoryURL = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let stem = url.deletingPathExtension().lastPathComponent
        let listing = url.deletingLastPathComponent().appendingPathComponent("\(stem) - listing.txt")
        if FileManager.default.fileExists(atPath: listing.path) {
            let confirm = alert("Replace “\(listing.lastPathComponent)”?",
                                "A file with this name already exists next to the profile and will be replaced.",
                                ["Replace", "Cancel"])
            guard confirm == .alertFirstButtonReturn else { return }
        }
        let r = Engine.shared.saveProfile(to: url, listing: listing, name: stem)
        guard r.ok else {
            _ = alert("Not saved", errorMessage(r.error, fallback: "The file could not be written."))
            return
        }
        let answer = alert("Saved \(r.entries) entries", """
            \(r.summary).

            Read “\(listing.lastPathComponent)” before you share the profile. To leave an entry out, \
            delete its line in “\(url.lastPathComponent)” (plain text, one entry per line).
            """, ["Show in Finder", "OK"])
        if answer == .alertFirstButtonReturn {
            NSWorkspace.shared.activateFileViewerSelecting([listing, url])
        }
    }

    /// "Use my writing as the base…": fold your learning into the base on this Mac.
    private func useWritingAsBase() {
        let answer = alert("Use your writing as the base?", """
            Kanmli copies what it learned from you into the base on this Mac. The base stays when you \
            use “Forget everything I learned”, and your own learning keeps going on top of it. \
            Your learned words are backed up first.
            """, ["Use as the Base", "Cancel"])
        guard answer == .alertFirstButtonReturn else { return }
        let r = Engine.shared.useAsBase()
        _ = r.ok ? alert("The base now has \(r.entries) entries", r.summary + ".")
                 : alert("The base was not changed", errorMessage(r.error, fallback: "The base could not be updated."))
    }

    /// "Load a writing profile…": as the base, or added to your own learning.
    private func loadWritingProfile() {
        NSApp.activate(ignoringOtherApps: true)
        let panel = NSOpenPanel()
        panel.title = "Load a writing profile"
        panel.allowedContentTypes = [Self.profileType, Self.profileTypeV03]
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let check = Engine.shared.checkProfile(url)
        guard check.ok else {
            _ = alert("This file cannot be loaded", errorMessage(check.error, fallback: "The file could not be read."))
            return
        }
        let current = Engine.shared.baseInfo()
        let name = check.name.isEmpty ? url.deletingPathExtension().lastPathComponent : check.name
        let replaces = current.isActive ? " It replaces the current base “\(current.name)”." : ""
        let answer = alert("Load “\(name)”?", """
            \(check.summary).

            As the base, it comes under your own learning: your own choices still win.\(replaces)
            Added to your own learning, its entries count as your own choices and show in Recently learned.
            Your learned words are backed up first.
            """, ["Use as the Base", "Add to My Learning", "Cancel"])
        guard answer != .alertThirdButtonReturn else { return }
        let r = Engine.shared.loadProfile(url, asBase: answer == .alertFirstButtonReturn)
        _ = r.ok ? alert("Loaded \(r.entries) entries", r.summary + ".")
                 : alert("Not loaded", errorMessage(r.error, fallback: "The profile could not be loaded."))
    }

    private func removeBase() {
        let b = Engine.shared.baseInfo()
        let answer = alert("Remove the base “\(b.name)”?", """
            Kanmli goes back to its own suggestions under your own learning. A backup is made first, \
            and you can load a writing profile again later.
            """, ["Remove", "Cancel"])
        if answer == .alertFirstButtonReturn && !Engine.shared.removeBase() {
            _ = alert("The base was not removed", "The file could not be changed.")
        }
    }

    private func showAbout() {
        NSApp.activate(ignoringOtherApps: true)
        let a = NSAlert()
        let v = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
        let words = Engine.shared.defaultWordsInfo()
        a.messageText = "Kanmli \(v)"
        a.informativeText = """
        Type Arabic in Latin letters (Arabizi), offline. Darija first.
        Space: insert the highlighted word · Enter: without a space · ↑↓ or ⌥1–9: choose · \
        Esc: keep the Latin · Shift+Space: Latin and a space · ⌃⇧D: \(Settings.dialect.label) ⇄ \(Settings.previousDialect.label).
        Letters: \(composer.layout?.name ?? "?"). Default word list: \(words.words) words, \(words.names) names.

        Engine: Type3arabi 1.1.5 (Apache-2.0). Language model: CC BY-NC-SA 4.0, personal non-commercial use.
        Learned words: \(Engine.userDirectory.path)
        """
        a.runModal()
    }
}
