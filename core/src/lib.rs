//! # kanmli-core
//!
//! A small C API over the vendored Type3arabi engine (`vendor/type3arabi-1.1.5/crates/t3a-engine`),
//! for the Kanmli macOS input method. Modelled on upstream's `crates/t3a-wasm/src/lib.rs`, with
//! three differences: the model is memory-mapped from a path, learning is persisted in a directory the
//! caller chooses (on macOS `~/Library/Application Support/Kanmli/user/`), and the state lives in a
//! handle instead of a thread-local, so tests can open several.
//!
//! Every function returning `*const c_char` returns UTF-8 JSON owned by the handle and valid until the
//! next call on that handle. No function lets a panic unwind into the caller. There is no network code
//! and nothing is written outside the user directory passed to `kanmli_open`.
//!
//! Learned layers, top first (`t3a_engine::user::Layered`): the person's own learning (journaled in
//! the user directory), a base writing profile (`profile.rs`), the default word list shipped with the
//! app (`words.rs`). Learned choices are filed under the Latin spelling only, so they apply in every
//! dialect; the default words apply in the dialects their row names.
//!
//! JSON shapes:
//! - list: `{"raw":"salam","key":"salam","dialect":"MAG","accepted":true,"sel":0,"items":[{"t":"سلام","k":"Word"},…]}`
//!   (the raw-Latin candidate is usually the last item, or index `0` when Latin was previously chosen for that spelling; `items` is empty when nothing is being typed)
//! - commit: `{"t":"سلام","space":true,"latin":"salam","rank":0,"arabic":true,"kind":"Word"}`

use std::ffi::{c_char, CStr, CString};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

mod learn;
pub mod profile;
pub mod score;
pub mod words;

use t3a_engine::align::{align, disagreements, Habits};
use t3a_engine::dialect::{argmax, fixed_profile, Dialect, DEFAULT_PRIOR};
use t3a_engine::session::CandidateKind;
use t3a_engine::shortcuts::Shortcuts;
use t3a_engine::user::MemoryUser;
use t3a_engine::{
    CommitHow, Engine, EngineSettings, InputChar, NoUser, Session, Trailing, UserScorer, UserStore,
};
use profile::{How, Profile};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
const MAX_IMPORT_BYTES: u64 = 64 * 1024 * 1024;

/// How a word is committed (`kanmli_commit`'s `how`).
pub const KANMLI_SPACE: u32 = 0;
pub const KANMLI_ENTER: u32 = 1;
pub const KANMLI_PUNCT: u32 = 2;
/// Commit the Latin exactly as typed, plus a space (Shift+Space).
pub const KANMLI_RAW_SPACE: u32 = 3;
/// Commit the Latin exactly as typed, no space (Esc).
pub const KANMLI_RAW: u32 = 4;
/// An explicit pick (arrow keys then Space, Option+number, click), with a space. Full learning weight
/// even for the first candidate; a plain `KANMLI_SPACE` on the first candidate is only a weak vote.
pub const KANMLI_PICK: u32 = 5;

/// Dialects (`kanmli_set_dialect`). Darija and standard Arabic are tuned and measured by Kanmli; the
/// others use the engine's model with Kanmli's general rules (`vendor/README.md`). `KANMLI_AUTO`
/// guesses the dialect from the words committed. The values of the first three never change: they are
/// stored in settings.
pub const KANMLI_DARIJA: u32 = 0;
pub const KANMLI_STANDARD: u32 = 1;
pub const KANMLI_AUTO: u32 = 2;
pub const KANMLI_EGYPTIAN: u32 = 3;
pub const KANMLI_LEVANTINE: u32 = 4;
pub const KANMLI_GULF: u32 = 5;
pub const KANMLI_IRAQI: u32 = 6;

/// The engine's fixed dialect for a `KANMLI_*` dialect; `None` for automatic.
pub fn fixed_dialect(d: u32) -> Option<Dialect> {
    match d {
        KANMLI_DARIJA => Some(Dialect::Mag),
        KANMLI_STANDARD => Some(Dialect::Msa),
        KANMLI_EGYPTIAN => Some(Dialect::Egy),
        KANMLI_LEVANTINE => Some(Dialect::Lev),
        KANMLI_GULF => Some(Dialect::Glf),
        KANMLI_IRAQI => Some(Dialect::Irq),
        _ => None,
    }
}

/// The base profile in the user folder, and the marker left when a bundled base was removed.
const BASE_FILE: &str = "base.kanmli";
/// The base file's name before version 0.4 (still read; replaced when the base changes).
const BASE_FILE_V03: &str = "base.lyprofile";
const BASE_REMOVED: &str = "base.removed";
/// Copies of the user folder kept in `../backups/` (also scripts/install.sh).
const BACKUPS_KEPT: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BaseSource {
    None,
    /// `base.kanmli` in the user folder.
    Own,
    /// The profile packaged inside the app (`scripts/package.sh`).
    Bundled,
}

/// One typing session over a shared engine, with its learning store.
/// The last committed word's score contribution, so a reopened replacement commit (Route a/c) is
/// not double-counted in `score.tsv` (and its pending weak vote can be cancelled under its own key).
struct LastCommitScore {
    key: String,
    word: String,
    bucket: usize,
    was_weak: bool,
    after_reopen: bool,
}

pub struct Kanmli {
    engine: &'static Engine,
    session: Session<'static>,
    store: Option<UserStore>,
    learning: bool,
    /// `KANMLI_DARIJA`, `KANMLI_STANDARD`, …, `KANMLI_AUTO`.
    dialect: u32,
    /// The last two committed Arabic words (context for the bigram), nearest last.
    recent: Vec<String>,
    last_commit_score: Option<LastCommitScore>,
    /// True between `reopen()` and the next `commit()` (distinguishes Route a/c replacements from
    /// an unrelated later commit followed by an in-place edit of an earlier word).
    reopened_pending: bool,
    accepted: bool,
    sel: usize,
    out: CString,
    /// Weak votes waiting for the correction window to pass.
    learner: learn::Learner,
    /// Spelling habits learned from confirmed pairs (rebuilt from the store).
    habits: Habits,
    /// The user folder (learning, base profile, score).
    user_dir: Option<PathBuf>,
    /// The base profile under the personal learning.
    base: Option<Profile>,
    base_source: BaseSource,
    /// A profile packaged inside the app, used as the base until the user loads or removes one.
    bundled_base: Option<PathBuf>,
    /// Words typed and first suggestions kept, per day (numbers only).
    score: score::Score,
    /// The default word list, and the layer built from it for `words_dialect`.
    words: words::Words,
    words_dialect: Option<Dialect>,
    /// That layer, for ranking without a user folder (the store holds its own copy).
    words_layer: Option<MemoryUser>,
}

/// What ranks the candidates: the store's layers, else the default words alone, else nothing.
fn scorer<'a>(store: &'a Option<UserStore>, words: &'a Option<MemoryUser>) -> &'a dyn UserScorer {
    match (store, words) {
        (Some(s), _) => s,
        (None, Some(w)) => w,
        (None, None) => &NoUser,
    }
}

fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn is_arabic(s: &str) -> bool {
    s.chars()
        .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c) || ('\u{0750}'..='\u{077F}').contains(&c))
}

fn settings_for(dialect: u32, habits: &Habits) -> EngineSettings {
    let mut s = EngineSettings::default();
    if !habits.is_empty() {
        s.shortcuts = Arc::new(Shortcuts::default().with_habits(habits.clone()));
    }
    s.fixed_dialect = fixed_dialect(dialect);
    s
}

impl Kanmli {
    fn list_json(&self) -> String {
        let list = self.session.candidates();
        let mut out = String::from("{\"raw\":");
        json_str(&mut out, &list.raw);
        out.push_str(",\"key\":");
        json_str(&mut out, &list.key);
        out.push_str(",\"dialect\":");
        json_str(&mut out, argmax(&self.session.dialect()).code());
        out.push_str(&format!(
            ",\"accepted\":{},\"sel\":{},\"items\":[",
            self.accepted,
            self.sel.min(list.items.len().saturating_sub(1))
        ));
        for (i, c) in list.items.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"t\":");
            json_str(&mut out, &c.text);
            out.push_str(",\"k\":");
            json_str(&mut out, &format!("{:?}", c.kind));
            out.push('}');
        }
        out.push_str("]}");
        out
    }

    fn set_out(&mut self, s: String) -> *const c_char {
        self.out = if s.as_bytes().contains(&0) {
            CString::new(s.replace('\0', "")).unwrap_or_default()
        } else {
            CString::new(s).unwrap_or_default()
        };
        self.out.as_ptr()
    }

    fn push(&mut self, ch: char) -> String {
        if self.session.is_empty() {
            let refs: Vec<&str> = self.recent.iter().map(String::as_str).collect();
            self.session.set_context(&refs);
        }
        let before = self.session.candidates().raw.chars().count();
        // The scorer borrows `self.store`; the session is a separate field.
        let user = scorer(&self.store, &self.words_layer);
        self.session.push(InputChar::new(ch), user);
        self.accepted = self.session.candidates().raw.chars().count() > before;
        self.sel = 0;
        self.list_json()
    }

    fn pop(&mut self) -> String {
        let user = scorer(&self.store, &self.words_layer);
        self.session.pop(user);
        self.accepted = true;
        self.sel = 0;
        self.list_json()
    }

    fn commit(&mut self, index: usize, how: u32) -> String {
        let list = self.session.candidates();
        if list.items.is_empty() {
            return String::from(
                "{\"t\":\"\",\"space\":false,\"latin\":\"\",\"key\":\"\",\"rank\":0,\"arabic\":false,\"weak\":false,\"kind\":\"None\"}",
            );
        }
        let latin = list.raw.clone();
        let top = list.items.first().map(|c| c.text.clone());
        let top_is_raw = list.items.first().is_some_and(|x| x.kind == CandidateKind::RawLatin);
        let raw_index = list
            .items
            .iter()
            .position(|c| c.kind == CandidateKind::RawLatin)
            .unwrap_or(list.items.len() - 1);
        let (index, engine_how) = match how {
            KANMLI_ENTER => (index, CommitHow::Enter),
            KANMLI_PUNCT => (index, CommitHow::Punctuation),
            KANMLI_RAW_SPACE => (raw_index, CommitHow::Space),
            KANMLI_RAW => (raw_index, CommitHow::Enter),
            _ => (index, CommitHow::Space),
        };
        let c = self.session.commit(index, engine_how);
        if self.dialect == KANMLI_AUTO {
            self.refresh_words(); // the guessed dialect may have changed
        }
        let explicit = c.rank > 0 || how == KANMLI_PICK || how == KANMLI_RAW || how == KANMLI_RAW_SPACE;
        let mut weak = false;
        if self.learning && c.learnable && !c.key.is_empty() && self.store.is_some() {
            if explicit {
                let rejected = if c.rank > 0 && !top_is_raw {
                    top.as_deref()
                } else {
                    None
                };
                self.learner.cancel(&c.key, &c.shown);
                if let Some(store) = &self.store {
                    store.record_confirm(&c.key, &c.shown, rejected);
                }
                self.learn_habit(&c.key, &c.shown, rejected);
            } else if c.kind != CandidateKind::RawLatin {
                weak = true;
                self.learner.queue(&c.key, &c.shown);
            }
        }
        let arabic = is_arabic(&c.text);
        let after_reopen = std::mem::take(&mut self.reopened_pending);
        self.last_commit_score = None;
        if self.learning && c.learnable && arabic && !c.key.is_empty() {
            self.score.add(score::COMMITTED);
            let bucket = if c.rank > 0 { score::PICKED } else { score::KEPT };
            self.score.add(bucket);
            self.last_commit_score = Some(LastCommitScore {
                key: c.key.clone(),
                word: c.text.clone(),
                bucket,
                was_weak: c.rank == 0 && weak,
                after_reopen,
            });
        }
        self.write_settled(false);
        if arabic {
            self.recent.push(t3a_engine::arabic::strip_marks(&c.text));
            let excess = self.recent.len().saturating_sub(2);
            self.recent.drain(..excess);
        }
        self.sel = 0;
        let mut out = String::from("{\"t\":");
        json_str(&mut out, &c.text);
        out.push_str(&format!(
            ",\"space\":{},\"latin\":",
            c.trailing == Trailing::Space
        ));
        json_str(&mut out, &latin);
        out.push_str(",\"key\":");
        json_str(&mut out, &c.key);
        out.push_str(&format!(
            ",\"rank\":{},\"arabic\":{},\"weak\":{},\"kind\":",
            c.rank, arabic, weak
        ));
        json_str(&mut out, &format!("{:?}", c.kind));
        out.push('}');
        out
    }

    /// Write the weak votes that left the correction window (all of them with `all`).
    fn write_settled(&mut self, all: bool) {
        let settled = self.learner.take_settled(all);
        if let Some(store) = &self.store {
            for p in settled {
                store.record_weak(&p.key, &p.word);
            }
        }
    }

    /// The posterior used to align words for habits: the current profile's.
    fn align_pi(&self) -> t3a_engine::Posterior {
        self.session.dialect()
    }

    /// The habit steps one confirmed (key → word) teaches, given the words rejected for that key:
    /// the spans where `word` reads the Latin differently from a rejected word.
    fn habit_steps(&self, key: &str, word: &str, rejected: &[String]) -> Vec<t3a_engine::align::AlignStep> {
        if !learn::is_arabic_word(word) {
            return Vec::new();
        }
        let (seed, params, pi) = (self.engine.seed(), self.engine.params(), self.align_pi());
        let Some((fin, _)) = align(seed, params, &pi, key, word) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for r in rejected {
            if let Some((rej, _)) = align(seed, params, &pi, key, r) {
                for s in disagreements(&fin, &rej) {
                    if !out.contains(&s) {
                        out.push(s);
                    }
                }
            }
        }
        out
    }

    /// Add one confirmed (key → word, replacing `rejected`) to the habits and hand them to the session.
    fn learn_habit(&mut self, key: &str, word: &str, rejected: Option<&str>) {
        let Some(r) = rejected.filter(|_| self.habits.beta_max > 0.0) else {
            return;
        };
        let steps = self.habit_steps(key, word, &[t3a_engine::arabic::strip_marks(r)]);
        if !steps.is_empty() {
            self.habits.add(&steps, 1.0);
            self.apply_settings();
        }
    }

    /// Rebuild the habits from every confirmed choice in the store and the words rejected for it.
    fn rebuild_habits(&mut self) {
        let (b, k) = learn::habit_params();
        let mut h = Habits::new(b, k);
        if let Some(store) = self.store.as_ref().filter(|_| b > 0.0) {
            for (key, word, count) in store.choice_pairs() {
                let rejected = store.rejected(&key);
                let steps = self.habit_steps(&key, &word, &rejected);
                h.add(&steps, count.min(learn::HABIT_MAX_REPEAT) as f32);
            }
        }
        self.habits = h;
        self.apply_settings();
    }

    fn apply_settings(&mut self) {
        let pi = self.session.dialect();
        self.session.set_settings(settings_for(self.dialect, &self.habits));
        self.session.set_dialect(pi);
    }

    /// A correction: the word committed for `key` was `wrong`; the user ended with `fin`.
    fn correct(&mut self, key: &str, wrong: &str, fin: &str) -> bool {
        if !self.learning || key.is_empty() || key.len() > 32 || !learn::is_plausible_correction(wrong, fin) {
            return false;
        }
        let Some(store) = &self.store else {
            return false;
        };
        let canceled_wrong = self.learner.cancel(key, wrong);
        if canceled_wrong {
            self.score.undo(score::KEPT);
        }
        store.record_confirm(key, fin, Some(wrong));
        self.learn_habit(key, fin, Some(wrong));
        // Only fold `last_commit_score` when the commit replaced a reopened word (Route a/c), so
        // editing an earlier word never steals a separate later commit that happens to equal `fin`.
        if let Some(last) = self.last_commit_score.take() {
            if last.after_reopen && last.word == fin && wrong != fin {
                self.score.undo(score::COMMITTED);
                self.score.undo(last.bucket);
                if last.was_weak {
                    self.learner.cancel(&last.key, fin);
                }
            }
        }
        self.score.add(score::CORRECTED);
        true
    }

    /// Letters for 1–2 Latin characters typed inside an Arabic word: the engine's readings of that
    /// chunk at that position (with the user's habits), then a fixed table. JSON list.
    fn letters(&self, latin: &str, pos: u32) -> String {
        use t3a_engine::seed::{POS_F, POS_I, POS_M};
        let pos = match pos {
            0 => POS_I,
            2 => POS_F,
            _ => POS_M,
        };
        let mut buf = t3a_engine::normalize::LatinBuffer::new();
        buf.set(latin);
        let mut eff = self.engine.seed().effective(buf.syms(), pos, &self.session.dialect());
        self.habits.blend(buf.syms(), pos, &mut eff);
        eff.sort_by(|a, b| b.lp.total_cmp(&a.lp));
        let mut out: Vec<String> = Vec::new();
        for r in eff {
            if r.arabic.is_empty() || r.arabic.len() > 2 {
                continue;
            }
            let t = t3a_engine::alphabet::decode(&r.arabic);
            if !out.contains(&t) {
                out.push(t);
            }
        }
        for t in learn::letter_table(latin) {
            if !out.iter().any(|o| o == t) {
                out.push(t.to_string());
            }
        }
        out.truncate(9);
        let mut j = String::from("{\"raw\":");
        json_str(&mut j, latin);
        j.push_str(",\"items\":[");
        for (i, t) in out.iter().enumerate() {
            if i > 0 {
                j.push(',');
            }
            j.push_str("{\"t\":");
            json_str(&mut j, t);
            j.push_str(",\"k\":\"Letter\"}");
        }
        j.push_str("]}");
        j
    }

    fn recent_json(&self, n: usize) -> String {
        let mut j = String::from("[");
        if let Some(store) = &self.store {
            for (i, (k, w)) in store.recent(n).iter().enumerate() {
                if i > 0 {
                    j.push(',');
                }
                j.push_str("{\"latin\":");
                json_str(&mut j, k);
                j.push_str(",\"word\":");
                json_str(&mut j, if w == t3a_engine::user::RAW_LATIN { "" } else { w });
                j.push_str(&format!(",\"raw\":{}}}", w == t3a_engine::user::RAW_LATIN));
            }
        }
        j.push(']');
        j
    }

    fn reopen(&mut self, latin: &str, rank: usize) -> String {
        let user = scorer(&self.store, &self.words_layer);
        self.session.restore(latin, user);
        self.accepted = true;
        self.reopened_pending = true;
        self.sel = rank.min(self.session.candidates().items.len().saturating_sub(1));
        self.list_json()
    }

    fn set_dialect(&mut self, d: u32) {
        let d = if d > KANMLI_IRAQI { KANMLI_DARIJA } else { d };
        self.dialect = d;
        self.session.set_settings(settings_for(d, &self.habits));
        self.session.set_dialect(fixed_dialect(d).map_or(DEFAULT_PRIOR, fixed_profile));
        self.words_dialect = None;
        self.refresh_words();
        // Re-rank the word being typed under the new dialect.
        let raw = self.session.candidates().raw.clone();
        if !raw.is_empty() {
            let user = scorer(&self.store, &self.words_layer);
            self.session.restore(&raw, user);
        }
    }

    /// Build the default-words layer for the current dialect (once; stored in `store` if present,
    /// else in `words_layer`).
    fn refresh_words(&mut self) {
        let d = argmax(&self.session.dialect());
        if self.words_dialect == Some(d) {
            return;
        }
        self.words_dialect = Some(d);
        let layer = (!self.words.is_empty()).then(|| self.words.for_dialect(d));
        if let Some(store) = &self.store {
            store.set_defaults(layer);
            self.words_layer = None;
        } else {
            self.words_layer = layer;
        }
    }

    /// Use the default word list in `text` (rows with problems are left out). Returns the rows used.
    fn set_words(&mut self, text: &str) -> usize {
        self.words = words::Words::parse(text).0;
        self.words_dialect = None;
        self.refresh_words();
        self.words.rows.len()
    }

    /// Wait (at most `timeout`) until the store's writer thread has processed every prior command.
    fn flush(&self, timeout: Duration) -> bool {
        match &self.store {
            Some(store) => store.flush(timeout),
            None => true,
        }
    }
}

fn io_err(msg: &str) -> std::io::Error {
    std::io::Error::other(msg.to_string())
}

/// Read a regular file up to `max_bytes` (refuses directories, FIFOs, and oversized files).
fn read_file_limited(path: &Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
    let f = File::open(path)?;
    if !f.metadata()?.is_file() {
        return Err(io_err("not a regular file"));
    }
    let mut buf = Vec::new();
    f.take(max_bytes.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(io_err("the file is too large"));
    }
    Ok(buf)
}

fn read_text_limited(path: &Path, max_bytes: u64) -> std::io::Result<String> {
    let bytes = read_file_limited(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| io_err(&e.to_string()))
}

/// Write `bytes` to `path` atomically through a unique exclusive temp file in the same folder.
fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("kanmli");
    let tmp = path.with_file_name(format!(".{name}.{}.{seq}.tmp-kanmli", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let res = (|| -> std::io::Result<()> {
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Write `text` to `path` through a unique exclusive temp file in the same folder.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    write_bytes_atomic(path, text.as_bytes())
}

/// Writing profiles and the base layer (see `profile.rs`).
impl Kanmli {
    /// Load the base: `base.kanmli` in the user folder, else the profile packaged in the app
    /// (unless the user removed it), else none.
    fn load_base(&mut self) {
        let own = self.user_dir.as_ref().and_then(|d| {
            [BASE_FILE, BASE_FILE_V03].into_iter().map(|f| d.join(f)).find(|p| p.exists())
        });
        let removed = self.user_dir.as_ref().is_some_and(|d| d.join(BASE_REMOVED).exists());
        let (path, source) = match (own, &self.bundled_base) {
            (Some(p), _) => (Some(p), BaseSource::Own),
            (None, Some(b)) if !removed => (Some(b.clone()), BaseSource::Bundled),
            _ => (None, BaseSource::None),
        };
        let parsed = path
            .and_then(|p| read_text_limited(&p, profile::MAX_PROFILE_BYTES).ok())
            .and_then(|t| Profile::parse(&t).ok())
            .map(|(p, _)| p)
            .filter(|p| !p.is_empty());
        self.base_source = if parsed.is_some() { source } else { BaseSource::None };
        if let Some(store) = &self.store {
            store.set_base(parsed.as_ref().map(Profile::to_memory_user));
        }
        self.base = parsed;
    }

    /// True if `word` is in the model's dictionary.
    fn in_dictionary(&self, word: &str) -> bool {
        let Some(nodes) = self.engine.data().and_then(|d| d.trie_nodes().ok()) else {
            return true;
        };
        let Some(codes) = t3a_engine::alphabet::encode(&t3a_engine::arabic::strip_marks(word)) else {
            return false;
        };
        t3a_engine::search::walk_codes(nodes, 0, &codes)
            .is_some_and(|n| nodes.get(n as usize).is_some_and(|x| x.word > 0))
    }

    /// What was learned on this Mac that differs from the stock engine + default word list (and from
    /// the base). Reuses two sessions with `restore()` instead of pushing char-by-char per key.
    fn personal_profile(&self) -> Profile {
        let Some(store) = &self.store else {
            return Profile::default();
        };
        let base = self.base.as_ref();
        let mag_words = (!self.words.is_empty()).then(|| self.words.for_dialect(Dialect::Mag));
        let msa_words = (!self.words.is_empty()).then(|| self.words.for_dialect(Dialect::Msa));
        let mut mag_s = Session::new(self.engine, settings_for(KANMLI_DARIJA, &Habits::default()));
        mag_s.set_dialect(fixed_profile(Dialect::Mag));
        let mut msa_s = Session::new(self.engine, settings_for(KANMLI_STANDARD, &Habits::default()));
        msa_s.set_dialect(fixed_profile(Dialect::Msa));
        let mut tops = |key: &str| -> [Option<String>; 2] {
            let mut out: [Option<String>; 2] = [None, None];
            let pairs = [
                (&mut mag_s, mag_words.as_ref().map_or(&NoUser as &dyn UserScorer, |w| w)),
                (&mut msa_s, msa_words.as_ref().map_or(&NoUser as &dyn UserScorer, |w| w)),
            ];
            for (i, (s, scorer)) in pairs.into_iter().enumerate() {
                s.restore(key, scorer);
                out[i] = s
                    .candidates()
                    .items
                    .first()
                    .filter(|c| c.kind != CandidateKind::RawLatin)
                    .map(|c| c.text.clone());
                s.reset();
            }
            out
        };
        store
            .with_model(|u| Profile::from_user(u, base, &mut tops))
            .unwrap_or_default()
    }

    /// How this person writes: the base with the personal learning over it.
    fn writing(&self) -> Profile {
        let mine = self.personal_profile();
        match &self.base {
            Some(b) => b.merged_with(&mine),
            None => mine,
        }
    }

    fn local_stamp(&self) -> String {
        let t = score::now_unix() + self.score.offset();
        let (y, m, d) = score::civil_from_days(t.div_euclid(86_400));
        let s = t.rem_euclid(86_400);
        format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", s / 3600, s % 3600 / 60, s % 60)
    }

    /// Copy the user folder to `../backups/user-<time>` (the last `BACKUPS_KEPT` copies are kept).
    fn backup(&mut self) -> std::io::Result<PathBuf> {
        let dir = self.user_dir.clone().ok_or_else(|| io_err("no user folder"))?;
        self.write_settled(false);
        self.flush(Duration::from_millis(500));
        let _ = self.score.save();
        let parent = dir.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(&dir);
        let root = parent.join("backups");
        let stamp = self.local_stamp();
        let mut target = root.join(format!("user-{stamp}"));
        let mut n = 2;
        while target.exists() {
            target = root.join(format!("user-{stamp}-{n}"));
            n += 1;
        }
        std::fs::create_dir_all(&target)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700));
        }
        for e in std::fs::read_dir(&dir)?.flatten() {
            let fname = e.file_name();
            let name = fname.to_string_lossy();
            if name == "compact.lock" || name.contains(".tmp") || name == ".DS_Store" {
                continue;
            }
            if e.file_type().is_ok_and(|t| t.is_file()) {
                let dst = target.join(&fname);
                std::fs::copy(e.path(), &dst)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o600));
                }
            }
        }
        let mut all: Vec<PathBuf> = std::fs::read_dir(&root)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("user-")))
            .collect();
        all.sort();
        let excess = all.len().saturating_sub(BACKUPS_KEPT);
        for old in &all[..excess] {
            let _ = std::fs::remove_dir_all(old);
        }
        Ok(target)
    }

    /// Save how this person writes to `path` (and a listing to read before sharing).
    fn save_profile(&self, path: &Path, listing: Option<&Path>, name: &str) -> std::io::Result<Profile> {
        let mut p = self.writing();
        p.name = profile::sanitize_name(name);
        if p.is_empty() {
            return Err(io_err("nothing learned yet that differs from Kanmli's own suggestions"));
        }
        if let Some(l) = listing {
            let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("the profile");
            write_atomic(l, &p.listing(&Profile::note_for_owner(file), &|w| self.in_dictionary(w)))?;
        }
        write_atomic(path, &p.write())?;
        Ok(p)
    }

    fn write_base(&mut self, p: &Profile) -> std::io::Result<()> {
        let dir = self.user_dir.clone().ok_or_else(|| io_err("no user folder"))?;
        write_atomic(&dir.join(BASE_FILE), &p.write())?;
        let _ = std::fs::remove_file(dir.join(BASE_FILE_V03));
        let _ = std::fs::remove_file(dir.join(BASE_REMOVED));
        self.load_base();
        Ok(())
    }

    /// Fold the personal learning into the base on this Mac (after a backup). The personal learning
    /// itself stays as it is.
    fn use_as_base(&mut self) -> std::io::Result<Profile> {
        let mut p = self.writing();
        if p.is_empty() {
            return Err(io_err("nothing learned yet that differs from Kanmli's own suggestions"));
        }
        if p.name.is_empty() {
            p.name = "My writing".into();
        }
        self.backup()?;
        self.write_base(&p)?;
        Ok(p)
    }

    /// Load a profile file as the base (replacing the current one) or into the personal learning.
    fn load_profile(&mut self, path: &Path, as_base: bool) -> std::io::Result<(Profile, usize)> {
        let text = read_text_limited(path, profile::MAX_PROFILE_BYTES)?;
        let (mut p, skipped) = Profile::parse(&text).map_err(|e| io_err(&e))?;
        if p.is_empty() {
            return Err(io_err("this writing profile has no entries"));
        }
        if self.store.is_none() {
            return Err(io_err("no user folder"));
        }
        self.backup()?;
        if as_base {
            if p.name.is_empty() {
                p.name = profile::sanitize_name(
                    path.file_stem().and_then(|s| s.to_str()).unwrap_or("Writing profile"),
                );
            }
            self.write_base(&p)?;
        } else if let Some(store) = &self.store {
            for (k, list) in &p.keys {
                for e in list.iter().filter(|e| matches!(e.how, How::Chosen | How::Latin)).rev() {
                    let w = if e.how == How::Latin { t3a_engine::user::RAW_LATIN } else { e.word.as_str() };
                    for _ in 0..e.strength {
                        store.record_confirm(k, w, None);
                    }
                }
                for e in list.iter().filter(|e| e.how == How::Often) {
                    for _ in 0..e.strength * profile::OFTEN_MIN {
                        store.record_weak(k, &e.word);
                    }
                }
                for e in list.iter().filter(|e| e.how == How::Rejected) {
                    for _ in 0..e.strength {
                        store.record_negative(k, &e.word);
                    }
                }
            }
            store.flush(Duration::from_millis(1000));
            self.rebuild_habits();
        }
        Ok((p, skipped))
    }

    /// Remove the base (after a backup). A base packaged in the app stays off from then on.
    fn remove_base(&mut self) -> std::io::Result<()> {
        let dir = self.user_dir.clone().ok_or_else(|| io_err("no user folder"))?;
        if self.base.is_some() {
            self.backup()?;
        }
        for f in [BASE_FILE, BASE_FILE_V03] {
            match std::fs::remove_file(dir.join(f)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        if self.bundled_base.is_some() {
            std::fs::write(
                dir.join(BASE_REMOVED),
                "The writing profile that came with Kanmli was removed. Delete this file to use it again.\n",
            )?;
        }
        self.load_base();
        Ok(())
    }

    fn base_info_json(&self) -> String {
        let mut j = String::from("{\"name\":");
        json_str(&mut j, self.base.as_ref().map_or("", |b| b.name.as_str()));
        let src = match self.base_source {
            BaseSource::None => "none",
            BaseSource::Own => "own",
            BaseSource::Bundled => "bundled",
        };
        j.push_str(&format!(
            ",\"entries\":{},\"source\":\"{src}\"}}",
            self.base.as_ref().map_or(0, |b| b.counts().entries)
        ));
        j
    }

    /// `{"ok","error","name","entries","chosen","own","often","rejected","latin","skipped"}`.
    fn profile_json(&self, r: Result<(Profile, usize), String>) -> String {
        let mut j = String::new();
        match r {
            Ok((p, skipped)) => {
                let c = p.counts();
                let own = p
                    .keys
                    .values()
                    .flatten()
                    .filter(|e| e.how == How::Chosen && !self.in_dictionary(&e.word))
                    .count();
                j.push_str("{\"ok\":true,\"error\":\"\",\"name\":");
                json_str(&mut j, &p.name);
                j.push_str(&format!(
                    ",\"entries\":{},\"chosen\":{},\"own\":{own},\"often\":{},\"rejected\":{},\"latin\":{},\"skipped\":{skipped}}}",
                    c.entries, c.chosen, c.often, c.rejected, c.latin
                ));
            }
            Err(e) => {
                j.push_str("{\"ok\":false,\"error\":");
                json_str(&mut j, &e);
                j.push_str(",\"name\":\"\",\"entries\":0,\"chosen\":0,\"own\":0,\"often\":0,\"rejected\":0,\"latin\":0,\"skipped\":0}");
            }
        }
        j
    }

    fn score_json(&mut self, days: u32) -> String {
        let t = self.score.totals(days as i64);
        format!(
            "{{\"committed\":{},\"kept\":{},\"picked\":{},\"corrected\":{}}}",
            t[score::COMMITTED],
            t[score::KEPT],
            t[score::PICKED],
            t[score::CORRECTED]
        )
    }
}

/// Rust-side helpers for tools (`src/bin/kanmli-profile.rs`), not part of the C API.
impl Kanmli {
    /// Open with a user folder (and an optional packaged base), as the app does.
    pub fn open_with_user(model: &Path, user_dir: &Path, bundled_base: Option<&Path>) -> Option<Box<Kanmli>> {
        let m = CString::new(model.to_str()?).ok()?;
        let u = CString::new(user_dir.to_str()?).ok()?;
        let kn = unsafe { kanmli_open(m.as_ptr(), u.as_ptr()) };
        if kn.is_null() {
            return None;
        }
        // SAFETY: `kn` came from `kanmli_open` (Box::into_raw).
        let mut b = unsafe { Box::from_raw(kn) };
        b.bundled_base = bundled_base.map(Path::to_path_buf);
        b.load_base();
        Some(b)
    }

    /// The first candidate for `latin` typed from scratch, with this handle's learning and base.
    pub fn top(&mut self, latin: &str) -> Option<String> {
        self.session.reset();
        self.recent.clear();
        for c in latin.chars() {
            self.push(c);
        }
        let top = self.session.candidates().items.first().map(|c| c.text.clone());
        self.session.reset();
        top
    }

    /// The learned keys of the personal model (choices, rejections and weak votes).
    pub fn learned_keys(&self) -> Vec<String> {
        let Some(store) = &self.store else {
            return Vec::new();
        };
        store
            .with_model(|u| {
                let mut k: Vec<String> = u.choices_by_key().into_iter().map(|(k, _)| k).collect();
                k.extend(u.negatives().into_iter().map(|(k, _, _)| k));
                k.extend(u.weak_votes().into_iter().map(|(k, _, _)| k));
                k.sort();
                k.dedup();
                k
            })
            .unwrap_or_default()
    }

    /// (choices, rejections, weak votes) in the personal model.
    pub fn learned_counts(&self) -> (usize, usize, usize) {
        self.store
            .as_ref()
            .and_then(|s| {
                s.with_model(|u| {
                    (
                        u.choices_by_key().iter().map(|(_, l)| l.len()).sum(),
                        u.negatives().len(),
                        u.weak_votes().len(),
                    )
                })
            })
            .unwrap_or((0, 0, 0))
    }

    pub fn writing_profile(&self) -> Profile {
        self.writing()
    }

    pub fn is_in_dictionary(&self, word: &str) -> bool {
        self.in_dictionary(word)
    }

    pub fn save_profile_pub(&self, path: &Path, listing: Option<&Path>, name: &str) -> std::io::Result<Profile> {
        self.save_profile(path, listing, name)
    }

    pub fn load_profile_pub(&mut self, path: &Path, as_base: bool) -> std::io::Result<Profile> {
        self.load_profile(path, as_base).map(|(p, _)| p)
    }
}

/// Rust-side helpers for `src/bin/kanmli-eval.rs` (not part of the C API).
impl Kanmli {
    /// Open a session without learning (for measuring).
    /// `params`: extra engine parameters in the data file's `PARM` syntax (`key = value` lines), for
    /// experiments; they apply to a private copy of the engine.
    pub fn open_for_eval(model: &Path, params: Option<&str>) -> Option<Box<Kanmli>> {
        let engine: &'static Engine = match params {
            None => engine_for(model)?,
            Some(p) => {
                let file = t3a_data::DataFile::open(model).ok()?;
                // Validate header/sections before leaking the memory mapping.
                if file.view().is_err() {
                    return None;
                }
                let file: &'static t3a_data::DataFile = Box::leak(Box::new(file));
                let mut e = Engine::new(file.view().ok()?).ok()?;
                let mut params = e.params().clone();
                params.merge_toml(p);
                e.set_params(params);
                Box::leak(Box::new(e))
            }
        };
        let mut kn = Kanmli {
            engine,
            session: Session::new(engine, settings_for(KANMLI_DARIJA, &Habits::default())),
            store: None,
            learning: false,
            dialect: KANMLI_DARIJA,
            recent: Vec::new(),
            last_commit_score: None,
            reopened_pending: false,
            accepted: true,
            sel: 0,
            out: CString::default(),
            learner: learn::Learner::default(),
            habits: Habits::default(),
            user_dir: None,
            base: None,
            base_source: BaseSource::None,
            bundled_base: None,
            score: score::Score::new(None),
            words: words::Words::default(),
            words_dialect: None,
            words_layer: None,
        };
        kn.set_dialect(KANMLI_DARIJA);
        Some(Box::new(kn))
    }

    pub fn set_dialect_pub(&mut self, d: u32) {
        self.set_dialect(d);
    }

    /// Use a default word list (the text of `data/default-words.tsv`); returns the rows used.
    pub fn set_words_pub(&mut self, text: &str) -> usize {
        self.set_words(text)
    }

    /// Experiment: replace the dialect posterior (MSA, LEV, EGY, GLF, IRQ, MAG).
    pub fn set_posterior(&mut self, pi: [f32; 6]) {
        self.session.set_dialect(pi);
    }

    /// The candidate texts for `latin` typed from scratch, without context.
    /// With the default words (if any), nothing learned.
    pub fn candidates_for(&mut self, latin: &str) -> Vec<String> {
        self.session.reset();
        for c in latin.chars() {
            let user = scorer(&None, &self.words_layer);
            self.session.push(InputChar::new(c), user);
        }
        let out = self.session.candidates().items.iter().map(|c| c.text.clone()).collect();
        self.session.reset();
        out
    }
}

/// The engine is loaded once per process and shared by every handle (a 60 MB memory map).
fn engine_for(model: &Path) -> Option<&'static Engine> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static ENGINES: OnceLock<Mutex<HashMap<PathBuf, &'static Engine>>> = OnceLock::new();
    let key = std::fs::canonicalize(model).unwrap_or_else(|_| model.to_path_buf());
    let map = ENGINES.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = map.lock() {
        if let Some(e) = guard.get(&key) {
            return Some(e);
        }
    }
    let file = t3a_data::DataFile::open(&key).ok()?;
    // Validate header/sections before leaking so invalid model files do not leak mappings permanently.
    if file.view().is_err() {
        return None;
    }
    let mut guard = map.lock().ok()?;
    if let Some(e) = guard.get(&key) {
        return Some(e);
    }
    let file: &'static t3a_data::DataFile = Box::leak(Box::new(file));
    let engine: &'static Engine = Box::leak(Box::new(Engine::new(file.view().ok()?).ok()?));
    guard.insert(key, engine);
    Some(engine)
}

fn guard<T>(default: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(default)
}

unsafe fn cstr<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller passes a NUL-terminated string (documented on each function).
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

unsafe fn cpath(p: *const c_char) -> Option<PathBuf> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller passes a NUL-terminated path (documented on each function).
    let bytes = unsafe { CStr::from_ptr(p) }.to_bytes();
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(bytes).ok().map(PathBuf::from)
    }
}

unsafe fn handle<'a>(kn: *mut Kanmli) -> Option<&'a mut Kanmli> {
    // SAFETY: `kn` is null or a live pointer returned by `kanmli_open` (documented on each function).
    unsafe { kn.as_mut() }
}

static EMPTY: &[u8] = b"{}\0";

fn empty() -> *const c_char {
    EMPTY.as_ptr().cast()
}

/// Open a session. `model_path`: the `type3arabi.dat` file (memory-mapped, read-only).
/// `user_dir`: where learned choices are kept (created if missing); NULL = no persistent learning.
/// Starts in the Darija profile with learning on. Returns NULL if the model cannot be loaded.
///
/// # Safety
/// Both arguments are NULL or NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn kanmli_open(model_path: *const c_char, user_dir: *const c_char) -> *mut Kanmli {
    guard(std::ptr::null_mut(), || {
        let Some(model) = (unsafe { cpath(model_path) }) else {
            return std::ptr::null_mut();
        };
        let Some(engine) = engine_for(&model) else {
            return std::ptr::null_mut();
        };
        // Records written before Kanmli 0.2 are read with the weak/explicit rule (`legacy_weak`).
        let dir = unsafe { cpath(user_dir) };
        if let Some(ref d) = dir {
            if !d.exists() && std::fs::create_dir_all(d).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
                }
            }
        }
        let store = dir
            .as_ref()
            .and_then(|d| UserStore::open_with(d, false, true).ok());
        let mut kn = Kanmli {
            engine,
            session: Session::new(engine, settings_for(KANMLI_DARIJA, &Habits::default())),
            store,
            learning: true,
            dialect: KANMLI_DARIJA,
            recent: Vec::new(),
            last_commit_score: None,
            reopened_pending: false,
            accepted: true,
            sel: 0,
            out: CString::default(),
            learner: learn::Learner::default(),
            habits: Habits::default(),
            user_dir: None,
            base: None,
            base_source: BaseSource::None,
            bundled_base: None,
            score: score::Score::new(None),
            words: words::Words::default(),
            words_dialect: None,
            words_layer: None,
        };
        kn.score = score::Score::new(dir.as_deref());
        kn.user_dir = dir;
        kn.set_dialect(KANMLI_DARIJA);
        kn.rebuild_habits();
        kn.load_base();
        Box::into_raw(Box::new(kn))
    })
}

/// Close a session (waits up to 500 ms for learned choices to reach the disk).
///
/// # Safety
/// `kn` is NULL or a pointer from `kanmli_open`, not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn kanmli_close(kn: *mut Kanmli) {
    if kn.is_null() {
        return;
    }
    guard((), || {
        // SAFETY: `kn` came from `Box::into_raw` in `kanmli_open` and is not used again.
        let mut b = unsafe { Box::from_raw(kn) };
        b.write_settled(true);
        b.flush(Duration::from_millis(500));
        let _ = b.score.save();
    })
}

/// Type one character (a Unicode scalar). Returns the list JSON; `accepted` is false when the
/// character cannot be part of a word (the caller treats it as punctuation).
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_push(kn: *mut Kanmli, ch: u32) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    let Some(c) = char::from_u32(ch) else {
        return empty();
    };
    let s = guard(String::from("{}"), || kn.push(c));
    kn.set_out(s)
}

/// Remove the last typed character (Backspace while composing). `items` is empty once the word is gone.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_pop(kn: *mut Kanmli) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    let s = guard(String::from("{}"), || kn.pop());
    kn.set_out(s)
}

/// The current candidate list.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_list(kn: *mut Kanmli) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    let s = guard(String::from("{}"), || kn.list_json());
    kn.set_out(s)
}

/// Commit candidate `index` (`how`: `KANMLI_SPACE`, `KANMLI_ENTER`, `KANMLI_PUNCT`; `KANMLI_RAW_SPACE` / `KANMLI_RAW` commit
/// the Latin as typed and ignore `index`). Learns the choice when learning is on. Returns commit JSON.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_commit(kn: *mut Kanmli, index: u32, how: u32) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    let s = guard(String::from("{}"), || kn.commit(index as usize, how));
    kn.set_out(s)
}

/// Reopen a committed word from its Latin text (Backspace right after a commit), highlighting `rank`
/// (the rank it was committed at). Returns the list JSON.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; `latin` is a NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kanmli_reopen(kn: *mut Kanmli, latin: *const c_char, rank: u32) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    let Some(latin) = (unsafe { cstr(latin) }) else {
        return empty();
    };
    let latin = latin.to_string();
    let s = guard(String::from("{}"), || kn.reopen(&latin, rank as usize));
    kn.set_out(s)
}

/// Forget the word being typed (not what was learned).
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_reset(kn: *mut Kanmli) {
    if let Some(kn) = unsafe { handle(kn) } {
        guard((), || {
            kn.session.reset();
            kn.reopened_pending = false;
            kn.sel = 0;
        })
    }
}

/// Forget the previous-words context (caret moved, focus changed).
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_clear_context(kn: *mut Kanmli) {
    if let Some(kn) = unsafe { handle(kn) } {
        kn.recent.clear();
        kn.reopened_pending = false;
    }
}

/// Set the dialect: `KANMLI_DARIJA` (Moroccan), `KANMLI_STANDARD` (standard Arabic), `KANMLI_EGYPTIAN`,
/// `KANMLI_LEVANTINE`, `KANMLI_GULF`, `KANMLI_IRAQI` or `KANMLI_AUTO`. Other values mean Darija.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_set_dialect(kn: *mut Kanmli, dialect: u32) {
    if let Some(kn) = unsafe { handle(kn) } {
        guard((), || kn.set_dialect(dialect))
    }
}

/// The current dialect (a `KANMLI_*` dialect value); `u32::MAX` for a NULL handle.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_dialect(kn: *mut Kanmli) -> u32 {
    unsafe { handle(kn) }.map_or(u32::MAX, |l| l.dialect)
}

/// Use the default word list at `path` (`data/default-words.tsv`, copied into the app when it is
/// built; rows with problems are left out). NULL or an unreadable file: no default words. Returns the
/// number of rows used, or -1 if the file could not be read.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; `path` is NULL or a NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kanmli_set_default_words(kn: *mut Kanmli, path: *const c_char) -> i32 {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return -1;
    };
    guard(-1, || {
        let path = unsafe { cpath(path) };
        let text = match path.map(|p| read_text_limited(&p, words::MAX_WORDS_BYTES)) {
            None => Ok(String::new()),
            Some(r) => r,
        };
        match text {
            Ok(t) => i32::try_from(kn.set_words(&t)).unwrap_or(i32::MAX),
            Err(_) => {
                kn.set_words("");
                -1
            }
        }
    })
}

/// The default word list in use: `{"words","names"}` (counts).
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_default_words_info(kn: *mut Kanmli) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    guard(empty(), || {
        let (w, n) = kn.words.counts();
        kn.set_out(format!("{{\"words\":{w},\"names\":{n}}}"))
    })
}

/// Turn learning from commits on or off (what was learned keeps being used for ranking).
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_set_learning(kn: *mut Kanmli, on: bool) {
    if let Some(kn) = unsafe { handle(kn) } {
        kn.learning = on;
    }
}

/// Forget everything learned (in memory and on disk).
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_forget(kn: *mut Kanmli) {
    if let Some(kn) = unsafe { handle(kn) } {
        guard((), || {
            if let Some(store) = &kn.store {
                store.wipe();
            }
            kn.recent.clear();
            kn.learner.pending.clear();
            kn.reopened_pending = false;
            kn.last_commit_score = None;
            kn.rebuild_habits();
        })
    }
}

/// Wait up to `timeout_ms` until learned choices are on disk. Returns true if they are.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_flush(kn: *mut Kanmli, timeout_ms: u32) -> bool {
    let Some(l) = (unsafe { handle(kn) }) else {
        return false;
    };
    guard(false, || {
        l.write_settled(false);
        let _ = l.score.save();
        l.flush(Duration::from_millis(timeout_ms as u64))
    })
}

/// Write what was learned to a `.t3learn` file at `path` (upstream's export format). Returns true on success.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; `path` is a NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kanmli_export(kn: *mut Kanmli, path: *const c_char) -> bool {
    let (Some(kn), Some(path)) = (unsafe { handle(kn) }, unsafe { cpath(path) }) else {
        return false;
    };
    guard(false, || {
        let Some(store) = &kn.store else {
            return false;
        };
        store
            .export(None)
            .and_then(|b| write_bytes_atomic(&path, &b))
            .is_ok()
    })
}

/// Merge learned choices from a `.t3learn` file. Returns the number of records imported, -1 on error.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; `path` is a NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kanmli_import(kn: *mut Kanmli, path: *const c_char) -> i32 {
    let (Some(kn), Some(path)) = (unsafe { handle(kn) }, unsafe { cpath(path) }) else {
        return -1;
    };
    guard(-1, || {
        let Some(store) = &kn.store else {
            return -1;
        };
        let Ok(bytes) = read_file_limited(&path, MAX_IMPORT_BYTES) else {
            return -1;
        };
        let Ok(file) = t3a_engine::learning_file::decode(&bytes) else {
            return -1;
        };
        match store.import(&file, false) {
            Ok(n) => {
                kn.rebuild_habits();
                i32::try_from(n).unwrap_or(i32::MAX)
            }
            Err(_) => -1,
        }
    })
}

/// A correction: the word committed for the Latin key `key` was `wrong`, and the user ended up with
/// `fin` (edited inside the word, re-chosen after reopening, or deleted and retyped). Learns
/// `key → fin` as a confirmed choice, negative evidence for `wrong`, cancels `wrong`'s weak vote and
/// updates the habits, but only when learning is on and `fin` is an Arabic word close to `wrong`.
/// Returns true if it learned.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; the strings are NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn kanmli_correct(
    kn: *mut Kanmli,
    key: *const c_char,
    wrong: *const c_char,
    fin: *const c_char,
) -> bool {
    let (Some(kn), Some(k), Some(w), Some(f)) =
        (unsafe { handle(kn) }, unsafe { cstr(key) }, unsafe { cstr(wrong) }, unsafe { cstr(fin) })
    else {
        return false;
    };
    let (k, w, f) = (k.to_string(), w.to_string(), f.to_string());
    guard(false, || kn.correct(&k, &w, &f))
}

/// Cancel the pending weak vote for (`key`, `word`): the word was reopened or deleted right after.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; the strings are NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn kanmli_cancel_weak(kn: *mut Kanmli, key: *const c_char, word: *const c_char) -> bool {
    let (Some(kn), Some(k), Some(w)) = (unsafe { handle(kn) }, unsafe { cstr(key) }, unsafe { cstr(word) })
    else {
        return false;
    };
    let (k, w) = (k.to_string(), w.to_string());
    guard(false, || {
        let canceled = kn.learner.cancel(&k, &w);
        if canceled {
            kn.score.undo(score::KEPT);
        }
        canceled
    })
}

/// Letters to offer for `latin` (1–2 characters) typed inside an Arabic word. `pos`: 0 the word
/// continues after the caret only, 1 on both sides, 2 before the caret only. JSON `{"raw","items"}`.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; `latin` is a NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kanmli_letters(kn: *mut Kanmli, latin: *const c_char, pos: u32) -> *const c_char {
    let (Some(kn), Some(l)) = (unsafe { handle(kn) }, unsafe { cstr(latin) }) else {
        return empty();
    };
    let l = l.to_string();
    let s = guard(String::from("{}"), || kn.letters(&l, pos));
    kn.set_out(s)
}

/// The `n` most recently learned choices, newest first: JSON `[{"latin","word","raw"}]`.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_recent(kn: *mut Kanmli, n: u32) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    let s = guard(String::from("[]"), || kn.recent_json(n as usize));
    kn.set_out(s)
}

/// Forget one learned choice (`latin` → `word`; an empty `word` means "keep the Latin").
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; the strings are NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn kanmli_forget_item(kn: *mut Kanmli, latin: *const c_char, word: *const c_char) {
    let (Some(kn), Some(l), Some(w)) = (unsafe { handle(kn) }, unsafe { cstr(latin) }, unsafe { cstr(word) })
    else {
        return;
    };
    let (l, w) = (l.to_string(), w.to_string());
    guard((), || {
        let w = if w.is_empty() { t3a_engine::user::RAW_LATIN.to_string() } else { w };
        kn.learner.cancel(&l, &w);
        if let Some(store) = &kn.store {
            store.forget(&l, &w);
        }
        kn.rebuild_habits();
    })
}

/// The local time zone, in seconds east of UTC (for the per-day score and backup names).
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_set_utc_offset(kn: *mut Kanmli, seconds_east: i32) {
    if let Some(kn) = unsafe { handle(kn) } {
        kn.score.set_offset(seconds_east as i64);
    }
}

/// A writing profile packaged inside the app (`scripts/package.sh`): the base until the user loads
/// another or removes it. NULL: none.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; `path` is NULL or a NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kanmli_set_bundled_base(kn: *mut Kanmli, path: *const c_char) {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return;
    };
    guard((), || {
        let p = unsafe { cpath(path) };
        kn.bundled_base = p;
        if kn.base_source != BaseSource::Own {
            kn.load_base();
        }
    })
}

/// The active base: `{"name","entries","source"}` (`source`: "own", "bundled" or "none").
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_base_info(kn: *mut Kanmli) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    guard(empty(), || {
        let s = kn.base_info_json();
        kn.set_out(s)
    })
}

fn result_json(kn: &Kanmli, r: std::io::Result<(Profile, usize)>) -> String {
    kn.profile_json(r.map_err(|e| e.to_string()))
}

/// Read a writing profile file without loading it: its counts, or `ok:false` with the reason.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; `path` is a NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kanmli_check_profile(kn: *mut Kanmli, path: *const c_char) -> *const c_char {
    let (Some(kn), Some(path)) = (unsafe { handle(kn) }, unsafe { cpath(path) }) else {
        return empty();
    };
    guard(empty(), || {
        let r = read_text_limited(&path, profile::MAX_PROFILE_BYTES)
            .map_err(|e| e.to_string())
            .and_then(|t| Profile::parse(&t));
        let s = kn.profile_json(r);
        kn.set_out(s)
    })
}

/// Save how this person writes (the base with the personal learning over it, only what differs
/// from the stock engine) to `path`, and a listing to read to `listing_path` (NULL: none).
/// Returns the profile JSON of `kanmli_check_profile`.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; the strings are NULL (listing only) or
/// NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn kanmli_save_profile(
    kn: *mut Kanmli,
    path: *const c_char,
    listing_path: *const c_char,
    name: *const c_char,
) -> *const c_char {
    let (Some(kn), Some(path)) = (unsafe { handle(kn) }, unsafe { cpath(path) }) else {
        return empty();
    };
    guard(empty(), || {
        let listing = unsafe { cpath(listing_path) };
        let name = unsafe { cstr(name) }.unwrap_or("");
        let r = kn.save_profile(&path, listing.as_deref(), name).map(|p| (p, 0));
        let s = result_json(kn, r);
        kn.set_out(s)
    })
}

/// Fold the personal learning into the base on this Mac, after a backup of the user folder. The
/// personal learning stays. Returns the new base's profile JSON.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_use_as_base(kn: *mut Kanmli) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    guard(empty(), || {
        let r = kn.use_as_base().map(|p| (p, 0));
        let s = result_json(kn, r);
        kn.set_out(s)
    })
}

/// Load a writing profile, after a backup: as the base (`as_base`, replacing the current base) or
/// merged into the personal learning. Returns the loaded profile's JSON.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`; `path` is a NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn kanmli_load_profile(kn: *mut Kanmli, path: *const c_char, as_base: bool) -> *const c_char {
    let (Some(kn), Some(path)) = (unsafe { handle(kn) }, unsafe { cpath(path) }) else {
        return empty();
    };
    guard(empty(), || {
        let r = kn.load_profile(&path, as_base);
        let s = result_json(kn, r);
        kn.set_out(s)
    })
}

/// Remove the base, after a backup. Returns true on success.
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_remove_base(kn: *mut Kanmli) -> bool {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return false;
    };
    guard(false, || kn.remove_base().is_ok())
}

/// Words typed over the last `days` days (today included):
/// `{"committed","kept","picked","corrected"}` (kept: the first suggestion was right).
///
/// # Safety
/// `kn` is NULL or a live pointer from `kanmli_open`.
#[no_mangle]
pub unsafe extern "C" fn kanmli_score(kn: *mut Kanmli, days: u32) -> *const c_char {
    let Some(kn) = (unsafe { handle(kn) }) else {
        return empty();
    };
    guard(empty(), || {
        let s = kn.score_json(days);
        kn.set_out(s)
    })
}

/// Arabic punctuation for `,` `;` `?` (other characters unchanged).
#[no_mangle]
pub extern "C" fn kanmli_arabic_punct(ch: u32) -> u32 {
    char::from_u32(ch).map_or(ch, |c| t3a_engine::display::punctuation(c, true) as u32)
}

#[cfg(test)]
mod tests;
