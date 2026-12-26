import Cocoa
import Carbon
import InputMethodKit

/// `Kanmli --register` (used by scripts/install.sh): register this bundle as an input source and
/// enable it. `--disable` turns it off (scripts/uninstall.sh). `--status` prints what macOS knows.
func inputSources() -> [TISInputSource] {
    guard let id = Bundle.main.bundleIdentifier, !id.isEmpty else { return [] }
    let filter = [kTISPropertyBundleID as String: id] as CFDictionary
    return (TISCreateInputSourceList(filter, true)?.takeRetainedValue() as? [TISInputSource]) ?? []
}

func prop(_ s: TISInputSource, _ key: CFString) -> Any? {
    guard let p = TISGetInputSourceProperty(s, key) else { return nil }
    return Unmanaged<AnyObject>.fromOpaque(p).takeUnretainedValue()
}

func printStatus() {
    let list = inputSources()
    if list.isEmpty { print("not registered") }
    for s in list {
        let id = prop(s, kTISPropertyInputSourceID) as? String ?? "?"
        let name = prop(s, kTISPropertyLocalizedName) as? String ?? "?"
        let enabled = (prop(s, kTISPropertyInputSourceIsEnabled) as? Bool) ?? false
        let selectable = (prop(s, kTISPropertyInputSourceIsSelectCapable) as? Bool) ?? false
        print("\(id)  name=\(name)  enabled=\(enabled)  selectable=\(selectable)")
    }
}

let args = CommandLine.arguments
if args.contains("--register") {
    let st = TISRegisterInputSource(Bundle.main.bundleURL as CFURL)
    print("register: \(st == noErr ? "ok" : "error \(st)")")
    var failed = st != noErr
    for s in inputSources() {
        let e = TISEnableInputSource(s)
        print("enable: \(e == noErr ? "ok" : "error \(e)")")
        if e != noErr { failed = true }
    }
    printStatus()
    exit(failed ? 1 : 0)
}
if args.contains("--disable") {
    for s in inputSources() { _ = TISDisableInputSource(s) }
    printStatus()
    exit(0)
}
if args.contains("--select") {
    var failed = false
    for s in inputSources() {
        let st = TISSelectInputSource(s)
        print("select: \(st == noErr ? "ok" : "error \(st)")")
        if st != noErr { failed = true }
    }
    exit(failed ? 1 : 0)
}
if args.contains("--status") {
    printStatus()
    exit(0)
}
/// `Kanmli --migrate`: copy the learned words of a build from before version 0.4 (another name, another
/// folder) into Kanmli's folder if Kanmli has none yet, and its settings. The old folder is only read.
/// With `KANMLI_HOME` set, the words go there and the settings are left alone. Prints counts only.
if args.contains("--migrate") {
    let new = Engine.homeDirectory
    do {
        let n = try Migration.copyData(from: Migration.oldFolder, to: new)
        print(n > 0 ? "copied \(n) files of learned words from the earlier build into \(new.path)"
                    : "no learned words to copy (\(FileManager.default.fileExists(atPath: new.path) ? "Kanmli has its own already" : "no earlier build"))")
    } catch {
        print("error: the learned words were not copied: \(error.localizedDescription)")
        exit(1)
    }
    if !Engine.homeIsOverridden && Migration.copySettings(from: Migration.oldDefaultsDomain, to: Settings.store) {
        print("copied the earlier build's settings (dialect: \(Settings.dialect.name))")
    }
    exit(0)
}

/// `Kanmli --top [--dialect darija|standard|egyptian|levantine|gulf|iraqi|automatic] WORD…`: the first
/// suggestion for each Latin word, with what was learned, the base and the default words
/// (`KANMLI_HOME` chooses another user folder). For checking a packaged copy; nothing is learned.
if let i = args.firstIndex(of: "--top") {
    Engine.skipAutoMigration = true
    var rawArgs = Array(args[(i + 1)...])
    var words: [String] = []
    var dialect = Dialect.darija
    var k = 0
    while k < rawArgs.count {
        if rawArgs[k] == "--dialect" {
            guard k + 1 < rawArgs.count, let d = Dialect(key: rawArgs[k + 1]) else {
                fputs("error: invalid or missing --dialect (expected darija|standard|egyptian|levantine|gulf|iraqi|automatic)\n", stderr)
                exit(2)
            }
            dialect = d
            k += 2
        } else {
            words.append(rawArgs[k])
            k += 1
        }
    }
    rawArgs.removeAll()
    let e = Engine.shared
    guard e.isReady else { print("error: \(e.loadError ?? "the engine did not load")"); exit(1) }
    e.setLearning(false)
    e.setDialect(dialect)
    let b = e.baseInfo(), w = e.defaultWordsInfo()
    print("base\t\(b.source)\t\(b.entries)")
    print("default words\t\(w.words)\t\(w.names)")
    for word in words { print("\(word)\t\(e.top(word) ?? "")") }
    e.close()
    exit(0)
}

let connection = Bundle.main.infoDictionary?["InputMethodConnectionName"] as? String ?? "Kanmli_Connection"
guard let server = IMKServer(name: connection, bundleIdentifier: Bundle.main.bundleIdentifier) else {
    NSLog("Kanmli: could not start the input method server")
    exit(1)
}
_ = server

/// Remember the last Latin keyboard selected outside Kanmli ("Letters: follow my last Latin keyboard").
func noteLatinLayout() {
    if let id = KeyLayout.currentLatinLayout() { Settings.lastLatinLayout = id }
}
noteLatinLayout()
DistributedNotificationCenter.default().addObserver(
    forName: NSNotification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String),
    object: nil, queue: .main) { _ in noteLatinLayout() }
Settings.log("started, engine ready=\(Engine.shared.isReady) \(Engine.shared.loadError ?? "")")
_ = Engine.shared   // load the model now, not on the first key
// Flush pending weak votes, score counts and journal writes on graceful termination.
signal(SIGTERM, SIG_IGN)
signal(SIGINT, SIG_IGN)
let sigTermSource = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
sigTermSource.setEventHandler { Engine.shared.close(); exit(0) }
sigTermSource.resume()
let sigIntSource = DispatchSource.makeSignalSource(signal: SIGINT, queue: .main)
sigIntSource.setEventHandler { Engine.shared.close(); exit(0) }
sigIntSource.resume()
NSApplication.shared.setActivationPolicy(.accessory)
NSApplication.shared.run()
