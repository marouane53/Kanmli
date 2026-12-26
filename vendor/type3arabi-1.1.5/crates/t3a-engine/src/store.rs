//! Persistent, multi-process user store with journal, snapshot, tailing and compaction (docs/03 §9.4).
//!
//! Every process that loads the keyboard has its own `UserStore` over the same two files in
//! `%LOCALAPPDATA%\Type3arabi\user\`: the append-only `journal.t3j` (one 128-byte record per commit,
//! appended by each process's writer thread) and `snapshot.t3u` (the compacted model, see
//! `user::MemoryUser::encode_snapshot`). When the journal passes `COMPACT_AT_BYTES`, the writer that
//! notices merges both into a new snapshot and truncates the journal to what was appended meanwhile.
//! Compaction and appends are serialized by a lock *file* (`compact.lock`), which keeps this crate free
//! of platform APIs (R12); a stale lock (crashed process) expires after `LOCK_STALE`.

use crate::journal::{
    JournalRecord, KIND_CHOOSE, KIND_CONFIRM, KIND_FORGET, KIND_NEGATIVE, KIND_WEAK, KIND_WIPE,
    RECORD_SIZE,
};
use crate::user::{Layered, MemoryUser, SnapshotMark, UserScorer};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Sender, SyncSender};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const JOURNAL: &str = "journal.t3j";
const SNAPSHOT: &str = "snapshot.t3u";
const LOCK: &str = "compact.lock";
/// docs/03 §9.4: compact once the journal exceeds 256 KB (≈ 2,000 commits).
pub const COMPACT_AT_BYTES: u64 = 256 * 1024;
/// docs/03 §9.4: at most 50,000 keys survive a compaction (LRU by last use).
pub const MAX_KEYS: usize = 50_000;
/// Cap `own` offsets when `sync()` is not called in long-lived sessions.
const MAX_OWN_OFFSETS: usize = 4_096;
/// A lock file older than this belongs to a process that died while compacting.
const LOCK_STALE: Duration = Duration::from_secs(30);
/// How long a writer waits for a running compaction before appending anyway.
const LOCK_WAIT: Duration = Duration::from_secs(2);
/// Repeats per learned choice when a compacted model is exported (`MemoryUser::to_records`).
const EXPORT_MAX_REPEAT: u32 = 16;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

enum WriterCmd {
    Record(JournalRecord),
    Wipe,
    Flush(SyncSender<bool>),
}

/// Persistent user store managing learning, journal append, and cross-process tailing.
pub struct UserStore {
    dir: PathBuf,
    read_only: bool,
    model: Arc<RwLock<MemoryUser>>,
    tx: Mutex<Option<Sender<WriterCmd>>>,
    writer: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Journal bytes already applied to `model`.
    last_journal_offset: Arc<AtomicU64>,
    /// Offsets of records this process appended (already applied in memory when committed), skipped
    /// when tailing so that other processes' records around them are neither missed nor doubled.
    own: Arc<Mutex<Vec<u64>>>,
    /// (length, mtime) of the snapshot last loaded: a change means another process compacted.
    snapshot_stamp: Mutex<Option<(u64, SystemTime)>>,
    /// Kanmli: read old CHOOSE records with the weak/explicit rule of `replay_bytes`.
    legacy_weak: bool,
    /// Kanmli: a base profile under the personal model (`user::Layered`). Kept in memory only:
    /// never journaled, compacted, evicted or wiped.
    base: RwLock<Option<Arc<MemoryUser>>>,
    /// Kanmli: the default word list under the base (`user::Layered`). In memory only, like the base.
    defaults: RwLock<Option<Arc<MemoryUser>>>,
}

fn current_timestamp() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0)
}

fn snapshot_stamp(dir: &Path) -> Option<(u64, SystemTime)> {
    let m = std::fs::metadata(dir.join(SNAPSHOT)).ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// Apply whole records from `bytes` (a torn trailing record is ignored, bad CRCs skipped).
/// Kanmli: with `legacy_weak`, a CHOOSE record (written before KIND_WEAK / KIND_CONFIRM existed)
/// is an explicit pick only when the next record is the NEGATIVE for the same key and second (the
/// skipped top candidate); otherwise it was a plain Space on the top candidate and counts as weak.
fn replay_bytes(bytes: &[u8], user: &mut MemoryUser, legacy_weak: bool) {
    let recs: Vec<JournalRecord> = bytes
        .chunks_exact(RECORD_SIZE)
        .filter_map(|chunk| {
            let mut buf = [0u8; RECORD_SIZE];
            buf.copy_from_slice(chunk);
            JournalRecord::from_bytes(&buf)
        })
        .collect();
    for (i, rec) in recs.iter().enumerate() {
        if legacy_weak && rec.kind == KIND_CHOOSE {
            let explicit = recs.get(i + 1).is_some_and(|n| {
                n.kind == KIND_NEGATIVE && n.ts == rec.ts && n.latin_str() == rec.latin_str()
            });
            if !explicit {
                if let (Some(l), Some(a)) = (rec.latin_str(), rec.arabic_str()) {
                    user.record_weak(l, a);
                }
                continue;
            }
        }
        apply(rec, user);
    }
}

fn apply(rec: &JournalRecord, user: &mut MemoryUser) {
    match rec.kind {
        KIND_CHOOSE | KIND_CONFIRM => {
            if let (Some(l), Some(a)) = (rec.latin_str(), rec.arabic_str()) {
                user.record(l, a, 0, false, None);
            }
        }
        KIND_NEGATIVE => {
            if let (Some(l), Some(a)) = (rec.latin_str(), rec.arabic_str()) {
                user.record_negative(l, a);
            }
        }
        KIND_WEAK => {
            if let (Some(l), Some(a)) = (rec.latin_str(), rec.arabic_str()) {
                user.record_weak(l, a);
            }
        }
        KIND_FORGET => {
            if let (Some(l), Some(a)) = (rec.latin_str(), rec.arabic_str()) {
                user.forget(l, a);
            }
        }
        KIND_WIPE => *user = MemoryUser::new(),
        _ => {}
    }
}

/// The model from the snapshot plus the journal records it does not contain yet, and the journal
/// offset reached (docs/03 §9.4; the replay rule is explained at `user::SnapshotMark`).
#[cfg(test)]
fn load_all(dir: &Path) -> (MemoryUser, u64) {
    load_all_with(dir, false)
}

fn load_all_with(dir: &Path, legacy_weak: bool) -> (MemoryUser, u64) {
    let journal = std::fs::read(dir.join(JOURNAL)).unwrap_or_default();
    load_from_journal(dir, &journal, legacy_weak)
}

fn load_from_journal(dir: &Path, journal: &[u8], legacy_weak: bool) -> (MemoryUser, u64) {
    let aligned = journal.len() / RECORD_SIZE * RECORD_SIZE;
    let (mut user, start) = match std::fs::read(dir.join(SNAPSHOT))
        .ok()
        .and_then(|b| MemoryUser::decode_snapshot(&b))
    {
        Some((u, mark)) => {
            let still_there = mark.consumed as usize <= aligned
                && SnapshotMark::prefix_of(journal, mark.consumed) == mark.prefix_hash;
            (
                u,
                if still_there {
                    mark.consumed as usize
                } else {
                    0
                },
            )
        }
        None => (MemoryUser::new(), 0),
    };
    replay_bytes(&journal[start..aligned], &mut user, legacy_weak);
    (user, aligned as u64)
}

/// The compaction lock (a file created exclusively with an owner token; removed on drop only if owned).
struct LockFile {
    path: PathBuf,
    token: String,
}

impl LockFile {
    fn acquire(dir: &Path) -> std::io::Result<Option<LockFile>> {
        let path = dir.join(LOCK);
        let token = format!(
            "{}:{}\n",
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        );
        for _ in 0..2 {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    let _ = f.write_all(token.as_bytes());
                    return Ok(Some(LockFile { path, token }));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && lock_is_stale(&path) => {
                    let _ = std::fs::remove_file(&path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
}

impl Drop for LockFile {
    fn drop(&mut self) {
        if std::fs::read_to_string(&self.path).ok().as_deref() == Some(self.token.as_str()) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn lock_is_stale(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > LOCK_STALE)
}

/// Writers pause while another process compacts (it holds the lock for milliseconds).
fn wait_for_compaction(dir: &Path) {
    let path = dir.join(LOCK);
    let start = std::time::Instant::now();
    while path.exists() && !lock_is_stale(&path) && start.elapsed() < LOCK_WAIT {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Write `bytes` to `name` atomically (unique exclusive temp file in the same folder, then rename).
fn replace_file(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("{name}.{}.{seq}.tmp", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, dir.join(name)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Merge snapshot + journal into a new snapshot and truncate the journal (docs/03 §9.4). Returns
/// false when another process holds the lock. Crash-safe: the snapshot is replaced first and records
/// where the old journal ended; readers then replay correctly whether or not the journal has been
/// truncated yet.
pub fn compact(dir: &Path) -> std::io::Result<bool> {
    compact_with(dir, false)
}

fn compact_with(dir: &Path, legacy_weak: bool) -> std::io::Result<bool> {
    let Some(_lock) = LockFile::acquire(dir)? else {
        return Ok(false);
    };
    let journal = std::fs::read(dir.join(JOURNAL)).unwrap_or_default();
    let aligned = journal.len() / RECORD_SIZE * RECORD_SIZE;
    let (mut user, _) = load_from_journal(dir, &journal, legacy_weak);
    user.evict(MAX_KEYS);
    let mark = SnapshotMark {
        consumed: aligned as u64,
        prefix_hash: SnapshotMark::prefix_of(&journal, aligned as u64),
    };
    replace_file(dir, SNAPSHOT, &user.encode_snapshot(mark))?;
    // Records appended after our read (writers that passed `wait_for_compaction` just before the lock).
    let now = std::fs::read(dir.join(JOURNAL)).unwrap_or_default();
    let tail_end = now.len() / RECORD_SIZE * RECORD_SIZE;
    let tail = now.get(aligned..tail_end).unwrap_or(&[]);
    replace_file(dir, JOURNAL, tail)?;
    Ok(true)
}

impl UserStore {
    /// Open user store at `dir`. If `read_only` is true (e.g. AppContainer or private mode),
    /// no writes or writer thread are initiated.
    pub fn open(dir: &Path, read_only: bool) -> std::io::Result<Self> {
        Self::open_with(dir, read_only, false)
    }

    /// Kanmli: `legacy_weak` reads CHOOSE records written before KIND_WEAK existed as weak votes
    /// unless the record right after them shows an explicit pick (see `replay_bytes`).
    pub fn open_with(dir: &Path, read_only: bool, legacy_weak: bool) -> std::io::Result<Self> {
        if !read_only {
            let _ = std::fs::create_dir_all(dir);
        }
        let stamp = snapshot_stamp(dir);
        let (user, last_offset) = load_all_with(dir, legacy_weak);
        let model = Arc::new(RwLock::new(user));
        let last_journal_offset = Arc::new(AtomicU64::new(last_offset));
        let own: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));

        // Background writer thread if writable (R4: the store itself is opened lazily).
        let (tx, writer) = if !read_only {
            let (sender, receiver) = channel::<WriterCmd>();
            let dir2 = dir.to_path_buf();
            let own2 = Arc::clone(&own);
            match std::thread::Builder::new()
                .name("t3a-user-writer".into())
                .spawn(move || {
                    let j_path = dir2.join(JOURNAL);
                    let s_path = dir2.join(SNAPSHOT);
                    let mut pending_err = false;
                    while let Ok(cmd) = receiver.recv() {
                        match cmd {
                            WriterCmd::Flush(ack) => {
                                let ok = !pending_err;
                                pending_err = false;
                                let _ = ack.send(ok);
                            }
                            WriterCmd::Wipe => {
                                wait_for_compaction(&dir2);
                                let _lock = LockFile::acquire(&dir2).ok().flatten();
                                // Remove plaintext learned words from disk instead of keeping them behind KIND_WIPE.
                                let s_rm = std::fs::remove_file(&s_path);
                                let j_rm = std::fs::remove_file(&j_path);
                                let gone = |r: std::io::Result<()>| {
                                    r.is_ok()
                                        || r.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                                };
                                let removed_ok = gone(s_rm) && gone(j_rm);
                                if removed_ok {
                                    if let Ok(mut o) = own2.lock() {
                                        o.clear();
                                    }
                                } else {
                                    // Directory may be read-only while journal.t3j is still writable:
                                    // persist a durable KIND_WIPE tombstone; otherwise report failure on flush().
                                    let appended = JournalRecord::new(KIND_WIPE, current_timestamp(), "", "")
                                        .is_some_and(|rec| {
                                            OpenOptions::new()
                                                .append(true)
                                                .open(&j_path)
                                                .and_then(|mut f| {
                                                    f.write_all(&rec.to_bytes())?;
                                                    f.flush()?;
                                                    f.sync_all()
                                                })
                                                .is_ok()
                                        });
                                    if appended {
                                        if let Ok(mut o) = own2.lock() {
                                            o.clear();
                                        }
                                    } else {
                                        pending_err = true;
                                    }
                                }
                            }
                            WriterCmd::Record(rec) => {
                                wait_for_compaction(&dir2);
                                let Ok(mut f) =
                                    OpenOptions::new().create(true).append(true).open(&j_path)
                                else {
                                    pending_err = true;
                                    continue;
                                };
                                if f.write_all(&rec.to_bytes()).is_err() || f.flush().is_err() {
                                    pending_err = true;
                                    continue;
                                }
                                // An append lands at the end of the file: our handle's position is its end.
                                if let Ok(end) = f.stream_position() {
                                    if let Ok(mut o) = own2.lock() {
                                        if o.len() >= MAX_OWN_OFFSETS {
                                            o.clear();
                                        }
                                        o.push(end.saturating_sub(RECORD_SIZE as u64));
                                    }
                                    if end > COMPACT_AT_BYTES {
                                        drop(f);
                                        match compact_with(&dir2, legacy_weak) {
                                            Ok(true) => {
                                                if let Ok(mut o) = own2.lock() {
                                                    o.clear();
                                                }
                                            }
                                            Ok(false) => {}
                                            Err(_) => pending_err = true,
                                        }
                                    }
                                }
                            }
                        }
                    }
                }) {
                Ok(handle) => (Some(sender), Some(handle)),
                Err(_) => (None, None),
            }
        } else {
            (None, None)
        };

        Ok(Self {
            dir: dir.to_path_buf(),
            read_only,
            model,
            tx: Mutex::new(tx),
            writer: Mutex::new(writer),
            last_journal_offset,
            own,
            snapshot_stamp: Mutex::new(stamp),
            legacy_weak,
            base: RwLock::new(None),
            defaults: RwLock::new(None),
        })
    }

    /// Wait up to `timeout` until every command sent before this call has been processed by the
    /// writer thread. Returns true only when completed without durability errors (or read-only).
    pub fn flush(&self, timeout: Duration) -> bool {
        let sender = self.tx.lock().ok().and_then(|g| g.clone());
        let Some(tx) = sender else {
            return self.read_only;
        };
        let (ack_tx, ack_rx) = sync_channel(1);
        if tx.send(WriterCmd::Flush(ack_tx)).is_err() {
            return false;
        }
        ack_rx.recv_timeout(timeout).unwrap_or(false)
    }

    fn send_cmd(&self, cmd: WriterCmd) -> bool {
        let sender = self.tx.lock().ok().and_then(|g| g.clone());
        let Some(tx) = sender else {
            return false;
        };
        tx.send(cmd).is_ok()
    }

    fn has_writer(&self) -> bool {
        self.tx.lock().is_ok_and(|g| g.is_some())
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Tail the journal to pick up commits from other processes (docs/03 §9.4). A new snapshot (someone
    /// compacted) or a shorter journal means a full reload.
    pub fn sync(&self) {
        let journal_path = self.dir.join(JOURNAL);
        let current_len = std::fs::metadata(&journal_path).map_or(0, |m| m.len());
        let prev_offset = self.last_journal_offset.load(Ordering::Acquire);
        let stamp = snapshot_stamp(&self.dir);
        let snapshot_changed = self.snapshot_stamp.lock().is_ok_and(|s| *s != stamp);

        if snapshot_changed || current_len < prev_offset {
            let (user, offset) = load_all_with(&self.dir, self.legacy_weak);
            if let Ok(mut m) = self.model.write() {
                *m = user;
            }
            self.last_journal_offset.store(offset, Ordering::Release);
            if let Ok(mut s) = self.snapshot_stamp.lock() {
                *s = stamp;
            }
            if let Ok(mut o) = self.own.lock() {
                // Our records up to `offset` are in the reloaded model now. Offsets beyond the current
                // journal belong to the journal before a compaction: kept, they would hide another
                // app's record written at the same offset later (bug 2026-12).
                let len_now = std::fs::metadata(&journal_path).map_or(0, |m| m.len());
                o.retain(|&p| p >= offset && p < len_now);
            }
            return;
        }
        if current_len >= prev_offset + RECORD_SIZE as u64 {
            let Ok(mut f) = File::open(&journal_path) else {
                return;
            };
            if f.seek(SeekFrom::Start(prev_offset)).is_err() {
                return;
            }
            let mut buf = Vec::new();
            if f.read_to_end(&mut buf).is_err() {
                return;
            }
            let whole = buf.len() / RECORD_SIZE * RECORD_SIZE;
            let mut own = self.own.lock().ok();
            if let Ok(mut user) = self.model.write() {
                for (i, chunk) in buf[..whole].chunks_exact(RECORD_SIZE).enumerate() {
                    let at = prev_offset + (i * RECORD_SIZE) as u64;
                    if let Some(o) = own.as_mut() {
                        if let Some(pos) = o.iter().position(|&p| p == at) {
                            o.swap_remove(pos);
                            continue; // applied when it was committed here
                        }
                    }
                    let mut rec = [0u8; RECORD_SIZE];
                    rec.copy_from_slice(chunk);
                    if let Some(rec) = JournalRecord::from_bytes(&rec) {
                        apply(&rec, &mut user);
                    }
                }
            }
            self.last_journal_offset
                .store(prev_offset + whole as u64, Ordering::Release);
        }
    }

    /// Record a commit (docs/03 §9.3).
    pub fn record(&self, key: &str, word: &str, rank: usize, navigated: bool, top: Option<&str>) {
        // Always update in-memory model
        if let Ok(mut user) = self.model.write() {
            user.record(key, word, rank, navigated, top);
        }

        // Send to persistent writer if not read-only
        if self.has_writer() {
            let ts = current_timestamp();
            let rec = JournalRecord::new(KIND_CHOOSE, ts, key, word).or_else(|| {
                JournalRecord::new(KIND_CHOOSE, ts, key, &crate::arabic::strip_marks(word))
            });
            if let Some(rec) = rec {
                self.send_cmd(WriterCmd::Record(rec));
            }
            if rank > 0 && navigated {
                if let Some(t) = top {
                    if crate::arabic::strip_marks(t) != crate::arabic::strip_marks(word) {
                        if let Some(rec) = JournalRecord::new(
                            KIND_NEGATIVE,
                            ts,
                            key,
                            &crate::arabic::strip_marks(t),
                        ) {
                            self.send_cmd(WriterCmd::Record(rec));
                        }
                    }
                }
            }
        }
    }

    /// Export what was learned (everything since the last wipe), plus optional settings, as a
    /// `.t3learn` file (docs/03 §9.5). Always exported from the replayed model so forgotten entries
    /// do not leak before the first compaction.
    pub fn export(&self, settings: Option<&str>) -> std::io::Result<Vec<u8>> {
        let _ = self.flush(Duration::from_millis(500));
        let records = load_all_with(&self.dir, self.legacy_weak)
            .0
            .to_records(current_timestamp(), EXPORT_MAX_REPEAT);
        Ok(crate::learning_file::encode(&records, settings))
    }

    /// Import learned choices from a decoded `.t3learn` file. `replace` forgets the current learning
    /// first; otherwise the file is merged in. Records go through the journal like normal commits, so
    /// every running app picks them up. Returns the number of records imported.
    pub fn import(
        &self,
        file: &crate::learning_file::LearningFile,
        replace: bool,
    ) -> std::io::Result<usize> {
        if !self.has_writer() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the learning store is read-only here",
            ));
        }
        if replace {
            self.wipe();
        }
        let mut n = 0;
        for rec in &file.records {
            let (Some(l), Some(a)) = (rec.latin_str(), rec.arabic_str()) else {
                continue;
            };
            if !crate::journal::is_learning_kind(rec.kind) {
                continue;
            }
            // Under `legacy_weak`, imported upstream KIND_CHOOSE records must be saved as
            // KIND_CONFIRM so they are not silently downgraded to weak votes on next restart.
            let stored = if self.legacy_weak && rec.kind == KIND_CHOOSE {
                JournalRecord::new(KIND_CONFIRM, rec.ts, l, a).unwrap_or(*rec)
            } else {
                *rec
            };
            if let Ok(mut user) = self.model.write() {
                apply(&stored, &mut user);
            }
            self.send_cmd(WriterCmd::Record(stored));
            n += 1;
        }
        Ok(n)
    }

    fn send(&self, kind: u8, key: &str, word: &str) -> u64 {
        if !self.has_writer() {
            return 0;
        }
        let ts = current_timestamp();
        let rec = JournalRecord::new(kind, ts, key, word).or_else(|| {
            JournalRecord::new(kind, ts, key, &crate::arabic::strip_marks(word))
        });
        match rec {
            Some(rec) => u64::from(self.send_cmd(WriterCmd::Record(rec))),
            None => 0,
        }
    }

    /// Kanmli: a weak vote (plain Space on the top candidate). Returns the records sent (0 or 1).
    pub fn record_weak(&self, key: &str, word: &str) -> u64 {
        if let Ok(mut user) = self.model.write() {
            user.record_weak(key, word);
        }
        self.send(KIND_WEAK, key, word)
    }

    /// Kanmli: an explicit pick or a correction: `word` is the choice for `key`; `rejected` (the
    /// word the engine offered first, or the one that was corrected) gets negative evidence and loses
    /// its weak votes. Returns the number of records sent.
    pub fn record_confirm(&self, key: &str, word: &str, rejected: Option<&str>) -> u64 {
        let rejected = rejected.filter(|r| {
            crate::arabic::strip_marks(r) != crate::arabic::strip_marks(word) && !r.is_empty()
        });
        if let Ok(mut user) = self.model.write() {
            user.record(key, word, 0, false, None);
            if let Some(r) = rejected {
                user.record_negative(key, r);
            }
        }
        let mut n = self.send(KIND_CONFIRM, key, word);
        if let Some(r) = rejected {
            n += self.send(KIND_NEGATIVE, key, &crate::arabic::strip_marks(r));
        }
        n
    }

    /// Kanmli: negative evidence alone (`word` turned down for `key`), e.g. from a writing profile
    /// merged into the personal model. Returns the records sent (0 or 1).
    pub fn record_negative(&self, key: &str, word: &str) -> u64 {
        let base = crate::arabic::strip_marks(word);
        if base.is_empty() {
            return 0;
        }
        if let Ok(mut user) = self.model.write() {
            user.record_negative(key, &base);
        }
        self.send(KIND_NEGATIVE, key, &base)
    }

    /// Kanmli: forget one learned choice (and that key's negative evidence and weak votes).
    pub fn forget(&self, key: &str, word: &str) -> u64 {
        if let Ok(mut user) = self.model.write() {
            user.forget(key, word);
        }
        self.send(KIND_FORGET, key, word)
    }

    /// Kanmli: the `n` most recent choices (key, word), newest first.
    pub fn recent(&self, n: usize) -> Vec<(String, String)> {
        self.model.read().map_or_else(|_| Vec::new(), |m| m.recent(n))
    }

    /// Kanmli: the words the user rejected under `key`.
    pub fn rejected(&self, key: &str) -> Vec<String> {
        self.model
            .read()
            .map_or_else(|_| Vec::new(), |m| m.rejected(key))
    }

    /// Kanmli: every learned choice (explicit picks and corrections) with its count.
    pub fn choice_pairs(&self) -> Vec<(String, String, u32)> {
        self.model
            .read()
            .map_or_else(|_| Vec::new(), |m| m.choice_pairs())
    }

    /// Wipe all user learning (in memory and from disk).
    pub fn wipe(&self) {
        if let Ok(mut user) = self.model.write() {
            *user = MemoryUser::new();
        }
        self.last_journal_offset.store(0, Ordering::Release);
        if let Ok(mut s) = self.snapshot_stamp.lock() {
            *s = None;
        }
        self.send_cmd(WriterCmd::Wipe);
    }
}

impl Drop for UserStore {
    fn drop(&mut self) {
        if let Ok(mut tx) = self.tx.lock() {
            tx.take();
        }
        if let Ok(mut w) = self.writer.lock() {
            if let Some(handle) = w.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Kanmli: the base layer, the default word list and read access to the personal model.
impl UserStore {
    /// Put a base profile under the personal model (`None` removes it).
    pub fn set_base(&self, base: Option<MemoryUser>) {
        if let Ok(mut b) = self.base.write() {
            *b = base.filter(|u| !u.is_empty()).map(Arc::new);
        }
    }

    pub fn has_base(&self) -> bool {
        self.base.read().is_ok_and(|b| b.is_some())
    }

    /// Put a default word list under the base (`None` removes it).
    pub fn set_defaults(&self, words: Option<MemoryUser>) {
        if let Ok(mut d) = self.defaults.write() {
            *d = words.filter(|u| !u.is_empty()).map(Arc::new);
        }
    }

    pub fn has_defaults(&self) -> bool {
        self.defaults.read().is_ok_and(|d| d.is_some())
    }

    /// Run `f` on the personal model (what was learned on this Mac, without the base).
    pub fn with_model<R>(&self, f: impl FnOnce(&MemoryUser) -> R) -> Option<R> {
        self.model.read().ok().map(|m| f(&m))
    }

    /// Run `f` on the layers, top first: the personal model, the base, the default words.
    fn with_layers<R>(&self, f: impl FnOnce(&Layered) -> R) -> Option<R> {
        let m = self.model.read().ok()?;
        let base = self.base.read().ok().and_then(|b| b.clone());
        let words = self.defaults.read().ok().and_then(|d| d.clone());
        let mut layers: [&MemoryUser; 3] = [&m; 3];
        let mut n = 1;
        for l in [&base, &words].into_iter().flatten() {
            layers[n] = l;
            n += 1;
        }
        Some(f(&Layered { layers: &layers[..n] }))
    }
}

impl UserScorer for UserStore {
    fn usr(&self, key: &str, word: &str) -> f32 {
        self.with_layers(|l| l.usr(key, word)).unwrap_or(0.0)
    }

    fn sticky(&self, key: &str) -> Option<String> {
        self.with_layers(|l| l.sticky(key)).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_store_open_and_record() {
        let temp = std::env::temp_dir().join("t3a_test_store_1");
        let _ = std::fs::remove_dir_all(&temp);

        let store = UserStore::open(&temp, false).unwrap();
        store.record("7abibi", "حبيبي", 0, false, None);

        // Check scoring works
        assert!(store.usr("7abibi", "حبيبي") > 0.0);
        assert_eq!(store.sticky("7abibi"), Some("حبيبي".to_string()));

        // Let writer thread process
        std::thread::sleep(std::time::Duration::from_millis(50));

        // Reopen store from disk
        let store2 = UserStore::open(&temp, false).unwrap();
        assert_eq!(store2.sticky("7abibi"), Some("حبيبي".to_string()));

        let _ = std::fs::remove_dir_all(&temp);
    }

    /// Regression: a NEGATIVE journal record replayed as "user chose the empty string", which
    /// surfaced as a blank candidate that crashed the popup (DrawTextW on an empty buffer).
    #[test]
    fn export_then_import_moves_learning_to_another_store() {
        let a = std::env::temp_dir().join("t3a_test_store_export_a");
        let b = std::env::temp_dir().join("t3a_test_store_export_b");
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
        let src = UserStore::open(&a, false).unwrap();
        src.record("aghati", "أغاتي", 0, false, None); // U+0623 U+063A U+0627 U+062A U+064A
        src.wipe();
        src.record("shloonak", "شلونك", 1, true, Some("شلوونك"));
        std::thread::sleep(std::time::Duration::from_millis(150));
        let file = src.export(Some("[dialect]\nprofile = \"auto\"\n")).unwrap();
        drop(src);

        let parsed = crate::learning_file::decode(&file).unwrap();
        assert_eq!(parsed.records.len(), 2); // choice + negative; the pre-wipe choice is gone
        let dst = UserStore::open(&b, false).unwrap();
        dst.record("other", "غير", 0, false, None);
        assert_eq!(dst.import(&parsed, true).unwrap(), 2);
        assert_eq!(dst.sticky("shloonak").as_deref(), Some("شلونك"));
        assert!(dst.sticky("other").is_none()); // replace mode forgot the old learning
        std::thread::sleep(std::time::Duration::from_millis(150));
        drop(dst);
        // Persisted through the journal: a fresh reader sees the imported choice.
        let reopened = UserStore::open(&b, true).unwrap();
        assert_eq!(reopened.sticky("shloonak").as_deref(), Some("شلونك"));
        assert!(reopened.sticky("aghati").is_none());
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn navigated_choice_survives_reopen_without_empty_word() {
        let temp = std::env::temp_dir().join("t3a_test_store_negative");
        let _ = std::fs::remove_dir_all(&temp);
        let store = UserStore::open(&temp, false).unwrap();
        // User navigated to rank 2 (raw Latin) past the rank-1 word.
        store.record("hello", crate::user::RAW_LATIN, 2, true, Some("هله"));
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(store);

        let reopened = UserStore::open(&temp, true).unwrap();
        assert_eq!(
            reopened.sticky("hello").as_deref(),
            Some(crate::user::RAW_LATIN)
        );
        assert!(reopened.usr("hello", "هله") < 0.0); // negative evidence kept
        assert_eq!(reopened.usr("hello", ""), 0.0); // no empty word learned
        let _ = std::fs::remove_dir_all(&temp);
    }

    fn fresh(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("t3a_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn wait_for_writer() {
        std::thread::sleep(std::time::Duration::from_millis(150));
    }

    /// docs/03 §9.4: past 256 KB the journal is merged into the snapshot and truncated; nothing learned
    /// is lost, and a fresh reader (another app starting) sees the same choices.
    #[test]
    fn compaction_keeps_learning_and_bounds_the_journal() {
        let dir = fresh("compact");
        let store = UserStore::open(&dir, false).unwrap();
        let n = (COMPACT_AT_BYTES as usize / RECORD_SIZE) + 50;
        for i in 0..n {
            store.record(&format!("w{}", i % 300), "كلمة", 0, false, None); // U+0643 U+0644 U+0645 U+0629
        }
        store.record("7abibi", "حبيبي", 0, false, None); // U+062D U+0628 U+064A U+0628 U+064A
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let journal = std::fs::metadata(dir.join(JOURNAL)).unwrap().len();
        assert!(
            journal < COMPACT_AT_BYTES,
            "journal was not compacted: {journal} bytes"
        );
        assert!(dir.join(SNAPSHOT).exists());
        let reader = UserStore::open(&dir, true).unwrap();
        assert_eq!(reader.sticky("7abibi").as_deref(), Some("حبيبي"));
        assert_eq!(reader.sticky("w299").as_deref(), Some("كلمة"));
        // Counts survive, not just presence.
        assert_eq!(reader.usr("w7", "كلمة"), store.usr("w7", "كلمة"));
        // An export after compaction still carries the learning.
        let parsed = crate::learning_file::decode(&store.export(None).unwrap()).unwrap();
        assert!(parsed
            .records
            .iter()
            .any(|r| r.latin_str() == Some("7abibi")));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A compaction interrupted between writing the snapshot and truncating the journal (or a reader
    /// in between) must neither lose nor double-count records.
    #[test]
    fn interrupted_compaction_neither_loses_nor_doubles() {
        let dir = fresh("interrupted");
        let rec = |k: &str| {
            JournalRecord::new(KIND_CHOOSE, 1, k, "كلمة")
                .unwrap()
                .to_bytes()
        };
        let mut journal = Vec::new();
        for k in ["a", "b", "a"] {
            journal.extend_from_slice(&rec(k));
        }
        std::fs::write(dir.join(JOURNAL), &journal).unwrap();
        let (merged, _) = load_all(&dir);
        let mark = SnapshotMark {
            consumed: journal.len() as u64,
            prefix_hash: SnapshotMark::prefix_of(&journal, journal.len() as u64),
        };
        std::fs::write(dir.join(SNAPSHOT), merged.encode_snapshot(mark)).unwrap();
        // One more commit arrived; the journal is not truncated yet.
        journal.extend_from_slice(&rec("c"));
        std::fs::write(dir.join(JOURNAL), &journal).unwrap();
        let (before, _) = load_all(&dir);
        // Now truncated to the tail.
        std::fs::write(dir.join(JOURNAL), rec("c")).unwrap();
        let (after, _) = load_all(&dir);
        let mut expected = MemoryUser::new();
        for k in ["a", "b", "a", "c"] {
            expected.record(k, "كلمة", 0, false, None);
        }
        for u in [&before, &after] {
            for k in ["a", "b", "c"] {
                assert_eq!(u.usr(k, "كلمة"), expected.usr(k, "كلمة"), "{k}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Kanmli: the base stays under the personal model through a wipe and a compaction of a year
    /// of old records, and is never written to the journal or the snapshot.
    #[test]
    fn base_survives_wipe_compaction_and_old_records() {
        let dir = fresh("base");
        let store = UserStore::open(&dir, false).unwrap();
        let mut base = MemoryUser::new();
        base.record("9dim", "قديم", 0, false, None); // U+0642 U+062F U+064A U+0645
        store.set_base(Some(base));
        assert_eq!(store.sticky("9dim").as_deref(), Some("قديم"));
        let mut words = MemoryUser::new();
        words.record("lila", "ليلة", 0, false, None); // U+0644 U+064A U+0644 U+0629
        store.set_defaults(Some(words));
        store.wipe();
        assert_eq!(store.sticky("9dim").as_deref(), Some("قديم"));
        assert_eq!(store.sticky("lila").as_deref(), Some("ليلة"), "Kanmli: default words survive a wipe");
        // A year-old journal big enough to be compacted.
        let year_ago = current_timestamp().saturating_sub(366 * 24 * 3600);
        let mut journal = Vec::new();
        for i in 0..(COMPACT_AT_BYTES as usize / RECORD_SIZE + 10) {
            let r = JournalRecord::new(KIND_CONFIRM, year_ago, &format!("w{}", i % 500), "كلمة")
                .unwrap(); // U+0643 U+0644 U+0645 U+0629
            journal.extend_from_slice(&r.to_bytes());
        }
        drop(store);
        std::fs::write(dir.join(JOURNAL), &journal).unwrap();
        assert!(compact(&dir).unwrap());
        let store = UserStore::open(&dir, false).unwrap();
        let mut base = MemoryUser::new();
        base.record("9dim", "قديم", 0, false, None);
        store.set_base(Some(base));
        assert_eq!(store.sticky("9dim").as_deref(), Some("قديم"));
        assert_eq!(store.sticky("w7").as_deref(), Some("كلمة"));
        let snap = std::fs::read(dir.join(SNAPSHOT)).unwrap();
        let (personal, _) = MemoryUser::decode_snapshot(&snap).unwrap();
        assert!(!personal.has_choice("9dim"));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two apps learning at the same time: each sees the other's commits exactly once, whatever the
    /// interleaving of their appends (a store used to assume its own record sat at its read offset).
    #[test]
    fn two_processes_see_each_others_commits_once() {
        let dir = fresh("two");
        let a = UserStore::open(&dir, false).unwrap();
        let b = UserStore::open(&dir, false).unwrap();
        b.record("ahlan", "أهلا", 0, false, None); // U+0623 U+0647 U+0644 U+0627
        wait_for_writer();
        a.record("shukran", "شكرا", 0, false, None); // U+0634 U+0643 U+0631 U+0627
        wait_for_writer();
        a.sync();
        b.sync();
        let single = {
            let mut u = MemoryUser::new();
            u.record("ahlan", "أهلا", 0, false, None);
            u.record("shukran", "شكرا", 0, false, None);
            u
        };
        for s in [&a, &b] {
            assert_eq!(s.usr("ahlan", "أهلا"), single.usr("ahlan", "أهلا"));
            assert_eq!(s.usr("shukran", "شكرا"), single.usr("shukran", "شكرا"));
        }
        drop((a, b));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
