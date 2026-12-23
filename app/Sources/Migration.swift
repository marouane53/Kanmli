import Foundation

/// Builds before version 0.4 had another name. Their data folder and settings are copied, once, the
/// first time Kanmli starts (or by `Kanmli --migrate` from scripts/install.sh). The old folder and the
/// old settings are only read: they stay exactly as they are.
enum Migration {
    /// The data folder and the settings domain of the builds before 0.4.
    static let oldFolderName = "LocalYamli"
    static let oldDefaultsDomain = "com.localyamli.inputmethod.LocalYamli"
    /// Settings copied from them (`profile` becomes `dialect`).
    static let settingsKeys = ["profile", "learning", "digitRow", "letters", "lastLatinLayout", "theme"]
    /// Set in Kanmli's settings once they were looked at, so they are copied at most once.
    static let settingsMarker = "settingsCopiedFromEarlierBuild"

    static var oldFolder: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent(oldFolderName, isDirectory: true)
    }

    /// At the app's first start: the data folder (if Kanmli has none yet) and the settings.
    static func atFirstStart() {
        do {
            let n = try copyData(from: oldFolder, to: Engine.homeDirectory)
            if n > 0 { Settings.log("copied \(n) files from the earlier build's folder") }
        } catch {
            NSLog("Kanmli: could not copy the earlier build's learned words: \(error.localizedDescription)")
        }
        copySettings(from: oldDefaultsDomain, to: Settings.store)
    }

    /// Copy the folder `old` to `new` when `new` does not exist yet. Lock and temporary files are left
    /// out, and a journal record that was being written during the copy is cut from the copy. The copy
    /// goes to a temporary folder first, so an interrupted copy leaves nothing behind. Returns the
    /// number of files copied (0: nothing to do).
    @discardableResult
    static func copyData(from old: URL, to new: URL) throws -> Int {
        let fm = FileManager.default
        var st = stat()
        guard lstat(new.path, &st) != 0 else { return 0 }   // exists (including dangling symlink)
        var isDir: ObjCBool = false
        guard fm.fileExists(atPath: old.path, isDirectory: &isDir), isDir.boolValue else { return 0 }
        let oldVals = try old.resourceValues(forKeys: [.isSymbolicLinkKey])
        guard oldVals.isSymbolicLink != true else { return 0 }
        let base = old.resolvingSymlinksInPath().standardizedFileURL.path
        let newResolved = new.resolvingSymlinksInPath().standardizedFileURL.path
        if newResolved == base || newResolved.hasPrefix(base + "/") { return 0 }
        let tmp = new.deletingLastPathComponent()
            .appendingPathComponent(".\(new.lastPathComponent).copying.\(UUID().uuidString)")
        try fm.createDirectory(at: tmp, withIntermediateDirectories: true,
                               attributes: [.posixPermissions: 0o700])
        var moved = false
        defer { if !moved { try? fm.removeItem(at: tmp) } }
        var copied = 0
        guard let walk = fm.enumerator(at: old, includingPropertiesForKeys: [.isDirectoryKey, .isRegularFileKey]) else {
            return 0
        }
        for case let url as URL in walk {
            let path = url.resolvingSymlinksInPath().standardizedFileURL.path
            guard path.hasPrefix(base + "/") else { continue }
            let rel = String(path.dropFirst(base.count + 1))
            let target = tmp.appendingPathComponent(rel)
            let v = try url.resourceValues(forKeys: [.isDirectoryKey, .isRegularFileKey])
            if v.isDirectory == true {
                try fm.createDirectory(at: target, withIntermediateDirectories: true,
                                       attributes: [.posixPermissions: 0o700])
            } else if v.isRegularFile == true, !skip(url.lastPathComponent) {
                try fm.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true,
                                       attributes: [.posixPermissions: 0o700])
                try fm.copyItem(at: url, to: target)
                if url.lastPathComponent == "journal.t3j" { try wholeRecords(target) }
                copied += 1
            }
        }
        try fm.moveItem(at: tmp, to: new)
        moved = true
        return copied
    }

    /// Locks and half-written temporary files belong to the process that made them.
    static func skip(_ name: String) -> Bool {
        name == "compact.lock" || name.hasSuffix(".tmp") || name.contains(".tmp-") || name == ".DS_Store"
    }

    /// Cut a journal to whole 128-byte records (the engine appends after the last byte).
    static func wholeRecords(_ journal: URL) throws {
        let size = (try FileManager.default.attributesOfItem(atPath: journal.path)[.size] as? NSNumber)?.intValue ?? 0
        let whole = size / 128 * 128
        guard whole != size else { return }
        let h = try FileHandle(forWritingTo: journal)
        try h.truncate(atOffset: UInt64(whole))
        try h.close()
    }

    /// Copy the earlier build's settings into `store`, once. Returns true if anything was copied.
    @discardableResult
    static func copySettings(from domain: String, to store: UserDefaults) -> Bool {
        guard store.object(forKey: settingsMarker) == nil else { return false }
        store.set(true, forKey: settingsMarker)
        var any = false
        for key in settingsKeys {
            guard let v = CFPreferencesCopyAppValue(key as CFString, domain as CFString) else { continue }
            if key == "profile" {
                guard store.object(forKey: "dialect") == nil else { continue }
                let old = (v as? NSNumber)?.intValue ?? 0
                let d: Dialect
                switch old {
                case Int(Dialect.standard.rawValue): d = .standard
                case Int(Dialect.automatic.rawValue): d = .automatic
                default: d = .darija
                }
                store.set(d.key, forKey: "dialect")
                store.set((d == .darija ? Dialect.standard : Dialect.darija).key, forKey: "previousDialect")
                any = true
            } else if store.object(forKey: key) == nil {
                store.set(v, forKey: key)
                any = true
            }
        }
        return any
    }
}
