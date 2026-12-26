//! User model (docs/03 §9): `MemoryUser` implements the scoring and update rules in memory and its
//! snapshot encoding; `store::UserStore` persists it (journal + snapshot) across processes.

use crate::arabic::strip_marks;
use std::collections::HashMap;

/// What the ranking needs from the user model.
pub trait UserScorer {
    /// `USR(L, w)` feature (docs/03 §9.2). 0.0 when nothing is known.
    fn usr(&self, key: &str, word: &str) -> f32;
    /// Last choice for this key if it should be pinned to rank 1 (docs/03 §8 step 4).
    fn sticky(&self, key: &str) -> Option<String>;
}

/// A user model that knows nothing (learning disabled, or first run).
pub struct NoUser;

impl UserScorer for NoUser {
    fn usr(&self, _: &str, _: &str) -> f32 {
        0.0
    }
    fn sticky(&self, _: &str) -> Option<String> {
        None
    }
}

/// Word marker used for "the user chose raw Latin for this key".
pub const RAW_LATIN: &str = "\u{0}RAW";

#[derive(Clone, Debug, Default)]
struct Choice {
    word: String,
    count: u32,
    last: u64,
}

/// In-memory implementation of the docs/03 §9 rules (no time decay: `seq` is a logical clock).
#[derive(Default)]
pub struct MemoryUser {
    choices: HashMap<String, Vec<Choice>>,
    neg: HashMap<(String, String), u32>,
    words: HashMap<String, u32>,
    clock: u64,
    /// Kanmli: weak votes (a plain Space on the top candidate), by (key, base form). They add a
    /// small score bonus (`WEAK_WEIGHT` of a choice) and are never sticky.
    weak: HashMap<(String, String), u32>,
}

/// Kanmli: one weak vote counts this much of an explicit choice in `usr`.
pub const WEAK_WEIGHT: f32 = 0.25;

impl MemoryUser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a commit (docs/03 §9.3). `word` is the chosen candidate as it was listed (its marks
    /// kept: شكراً and شكرا, اللّه and الله are different choices; or `RAW_LATIN`); `top` is the rank-1
    /// candidate. Scores and negative evidence work on base forms, the sticky slot keeps the exact text.
    pub fn record(
        &mut self,
        key: &str,
        word: &str,
        rank: usize,
        navigated: bool,
        top: Option<&str>,
    ) {
        if key.len() > 32 {
            return;
        }
        let base = strip_marks(word);
        if base.len() > 84 {
            return;
        }
        self.clock = self.clock.saturating_add(1);
        let list = self.choices.entry(key.to_string()).or_default();
        match list.iter_mut().find(|c| c.word == word) {
            Some(c) => {
                c.count = c.count.saturating_add(1);
                c.last = self.clock;
            }
            None => list.push(Choice {
                word: word.to_string(),
                count: 1,
                last: self.clock,
            }),
        }
        list.sort_by_key(|c| std::cmp::Reverse(c.last));
        list.truncate(4);
        let w = self.words.entry(base.clone()).or_default();
        *w = w.saturating_add(1);
        // Choosing w explicitly clears any earlier negative evidence against it (docs/03 §9.3).
        if !self.neg.is_empty() {
            self.neg.remove(&(key.to_string(), base.clone()));
        }
        if rank > 0 && navigated {
            if let Some(t) = top.map(strip_marks) {
                if t != base && t.len() <= 84 {
                    let n = self.neg.entry((key.to_string(), t)).or_default();
                    *n = n.saturating_add(1);
                }
            }
        }
    }
}

impl MemoryUser {
    /// Replay of a journal NEGATIVE record: `word` was rank 1 for `key` and the user navigated
    /// past it. Only the negative evidence is recorded — never a choice (docs/03 §9.3).
    /// Kanmli: negative evidence also cancels the weak votes `word` had under `key`.
    pub fn record_negative(&mut self, key: &str, word: &str) {
        let word = strip_marks(word);
        if key.len() > 32 || word.is_empty() || word.len() > 84 {
            return;
        }
        if !self.weak.is_empty() {
            self.weak.remove(&(key.to_string(), word.clone()));
        }
        let n = self.neg.entry((key.to_string(), word)).or_default();
        *n = n.saturating_add(1);
    }

    /// Kanmli: a weak vote (plain Space on the top candidate).
    pub fn record_weak(&mut self, key: &str, word: &str) {
        let base = strip_marks(word);
        if key.len() > 32 || base.is_empty() || base.len() > 84 {
            return;
        }
        let w = self.weak.entry((key.to_string(), base)).or_default();
        *w = w.saturating_add(1).min(1000);
    }

    /// Kanmli: forget the choice `word` for `key` (exact text or base form), its weak votes and
    /// the key's negative evidence, so the engine's own ranking comes back for that key.
    pub fn forget(&mut self, key: &str, word: &str) {
        let base = strip_marks(word);
        if let Some(list) = self.choices.get_mut(key) {
            let mut removed = 0;
            list.retain(|c| {
                let hit = c.word == word || strip_marks(&c.word) == base;
                if hit {
                    removed += c.count;
                }
                !hit
            });
            if list.is_empty() {
                self.choices.remove(key);
            }
            if let Some(n) = self.words.get_mut(&base) {
                *n = n.saturating_sub(removed);
                if *n == 0 {
                    self.words.remove(&base);
                }
            }
        }
        self.weak.remove(&(key.to_string(), base));
        self.neg.retain(|(k, _), _| k != key);
    }

    /// Kanmli: the `n` most recent choices, newest first: (key, word as chosen).
    pub fn recent(&self, n: usize) -> Vec<(String, String)> {
        let mut all: Vec<(u64, &String, &String)> = self
            .choices
            .iter()
            .flat_map(|(k, l)| l.iter().map(move |c| (c.last, k, &c.word)))
            .collect();
        all.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        all.into_iter()
            .take(n)
            .map(|(_, k, w)| (k.clone(), w.clone()))
            .collect()
    }

    /// Kanmli: the words with negative evidence under `key` (the ones the user rejected).
    pub fn rejected(&self, key: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .neg
            .keys()
            .filter(|(k, _)| k == key)
            .map(|(_, w)| w.clone())
            .collect();
        v.sort();
        v
    }

    /// Kanmli: every choice with its count (explicit picks and corrections; weak votes excluded).
    pub fn choice_pairs(&self) -> Vec<(String, String, u32)> {
        let mut v: Vec<(String, String, u32)> = self
            .choices
            .iter()
            .flat_map(|(k, l)| l.iter().map(move |c| (k.clone(), c.word.clone(), c.count)))
            .collect();
        v.sort();
        v
    }
}

/// Kanmli: read access for writing profiles and the base layer.
impl MemoryUser {
    /// True if nothing was learned.
    pub fn is_empty(&self) -> bool {
        self.choices.is_empty() && self.neg.is_empty() && self.weak.is_empty()
    }

    /// True if `key` has a learned choice (picked, corrected or "keep the Latin").
    pub fn has_choice(&self, key: &str) -> bool {
        self.choices.get(key).is_some_and(|l| !l.is_empty())
    }

    /// True if the user picked, corrected or rejected something for `key` (weak votes do not count).
    pub fn has_explicit(&self, key: &str) -> bool {
        self.has_choice(key) || (!self.neg.is_empty() && self.neg.keys().any(|(k, _)| k == key))
    }

    /// Negative evidence against the base form `word` under `key`.
    pub fn negative_count(&self, key: &str, word: &str) -> u32 {
        if self.neg.is_empty() {
            return 0;
        }
        self.neg
            .get(&(key.to_string(), word.to_string()))
            .copied()
            .unwrap_or(0)
    }

    /// Learned choices by key, sorted by key; within a key the preferred (most recent) choice first.
    pub fn choices_by_key(&self) -> Vec<(String, Vec<(String, u32)>)> {
        let mut v: Vec<(String, Vec<(String, u32)>)> = self
            .choices
            .iter()
            .filter(|(_, l)| !l.is_empty())
            .map(|(k, l)| (k.clone(), l.iter().map(|c| (c.word.clone(), c.count)).collect()))
            .collect();
        v.sort();
        v
    }

    /// Negative evidence: (key, base form, count), sorted.
    pub fn negatives(&self) -> Vec<(String, String, u32)> {
        let mut v: Vec<(String, String, u32)> = self
            .neg
            .iter()
            .map(|((k, w), n)| (k.clone(), w.clone(), *n))
            .collect();
        v.sort();
        v
    }

    /// Weak votes: (key, base form, count), sorted.
    pub fn weak_votes(&self) -> Vec<(String, String, u32)> {
        let mut v: Vec<(String, String, u32)> = self
            .weak
            .iter()
            .map(|((k, w), n)| (k.clone(), w.clone(), *n))
            .collect();
        v.sort();
        v
    }
}

/// Kanmli: learned layers over the stock model, top first: the personal model, then a base profile
/// (a saved way of writing), then a shipped default word list. Upper layers win key by key: the first
/// layer with explicit evidence for a key (a pick, a correction or a rejection) decides it, and the
/// layers under it are ignored for that key; above it the scores add up. The first layer with a choice
/// for the key gives its preferred word first, unless a layer above rejected that word. Only the
/// personal model is journaled: the lower layers live in memory, so a wipe, a compaction or an eviction
/// of the personal model leaves them as they are.
pub struct Layered<'s, 'u> {
    pub layers: &'s [&'u MemoryUser],
}

impl UserScorer for Layered<'_, '_> {
    fn usr(&self, key: &str, word: &str) -> f32 {
        let mut s = 0.0;
        for l in self.layers {
            s += l.usr(key, word);
            if l.has_explicit(key) {
                break;
            }
        }
        s
    }

    fn sticky(&self, key: &str) -> Option<String> {
        for (i, l) in self.layers.iter().enumerate() {
            if l.has_explicit(key) {
                if !l.has_choice(key) {
                    return None;
                }
                let w = l.sticky(key)?;
                let b = strip_marks(&w);
                return self.layers[..i]
                    .iter()
                    .all(|above| above.negative_count(key, &b) == 0)
                    .then_some(w);
            }
        }
        None
    }
}

impl UserScorer for MemoryUser {
    fn usr(&self, key: &str, word: &str) -> f32 {
        // `word` is a base form; choices may carry marks (شكراً and شكرا both count for شكرا).
        let c = self.choices.get(key).map_or(0, |l| {
            l.iter()
                .filter(|c| c.word == word || strip_marks(&c.word) == word)
                .map(|c| c.count)
                .sum::<u32>()
        }) as f32;
        let weak = if self.weak.is_empty() {
            0.0
        } else {
            *self
                .weak
                .get(&(key.to_string(), word.to_string()))
                .unwrap_or(&0) as f32
        };
        let c = c + WEAK_WEIGHT * weak;
        let cw = *self.words.get(word).unwrap_or(&0) as f32;
        let n = if self.neg.is_empty() {
            0.0
        } else {
            *self
                .neg
                .get(&(key.to_string(), word.to_string()))
                .unwrap_or(&0) as f32
        };
        (1.0 + c).ln() + 0.3 * (1.0 + cw).ln() - 0.7 * (1.0 + n).ln()
    }

    fn sticky(&self, key: &str) -> Option<String> {
        let last = self.choices.get(key)?.first()?;
        let negated = if self.neg.is_empty() {
            0
        } else {
            self.neg
                .get(&(key.to_string(), strip_marks(&last.word)))
                .copied()
                .unwrap_or(0)
        };
        (negated == 0).then(|| last.word.clone())
    }
}

// ---------------------------------------------------------------------------------------------
// Snapshot (docs/03 §9.4): the compacted model, so the journal can be truncated.
//
// Layout (little-endian), all strings length-prefixed with one byte (keys ≤ 32 B, words ≤ 84 B):
//   magic u32 = 0x54335501 ('T3U' v1) | consumed u64 | prefix_hash u64 | clock u64
//   n_keys u32, per key: key, n u8, per choice: word, count u32, last u64
//   n_neg u32, per entry: key, word, count u32
//   n_words u32, per entry: word, count u32
//   fnv64 u64 over everything before it
// `consumed` = journal bytes already merged into this snapshot and `prefix_hash` = FNV-1a of the first
// min(consumed, 4096) bytes of that journal: a reader replays the journal from `consumed` only if the
// journal still starts with those bytes (not yet truncated), otherwise from 0 (already truncated to
// the unmerged tail). Either way nothing is applied twice or lost, even if compaction is interrupted.

pub const SNAPSHOT_MAGIC: u32 = 0x5433_5501;
/// Kanmli: v2 adds, after the words section, `n_weak u32, per entry: key, word, count u32`.
pub const SNAPSHOT_MAGIC_V2: u32 = 0x5433_5502;

/// FNV-1a 64 (snapshot checksum and journal prefix identity).
pub fn fnv64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Where the journal replay starts for a snapshot (see the layout above).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotMark {
    pub consumed: u64,
    pub prefix_hash: u64,
}

impl SnapshotMark {
    /// Journal prefix identity used by `prefix_hash`.
    pub fn prefix_of(journal: &[u8], consumed: u64) -> u64 {
        fnv64(&journal[..journal.len().min(consumed.min(4096) as usize)])
    }
}

fn put_str(out: &mut Vec<u8>, s: &str) -> bool {
    let Ok(n) = u8::try_from(s.len()) else {
        return false;
    };
    out.push(n);
    out.extend_from_slice(s.as_bytes());
    true
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8).map(|b| {
            let mut a = [0u8; 8];
            a.copy_from_slice(b);
            u64::from_le_bytes(a)
        })
    }
    fn str(&mut self) -> Option<String> {
        let n = self.u8()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
}

impl MemoryUser {
    /// Keep the `max_keys` most recently used keys (docs/03 §9.4 cap, LRU by last use).
    pub fn evict(&mut self, max_keys: usize) {
        if max_keys == 0 {
            self.choices.clear();
            self.neg.clear();
            self.weak.clear();
            self.words.clear();
            return;
        }
        if self.choices.len() > max_keys {
            let mut ranked: Vec<(u64, String)> = self
                .choices
                .iter()
                .map(|(k, l)| (l.iter().map(|c| c.last).max().unwrap_or(0), k.clone()))
                .collect();
            ranked.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let keys: std::collections::HashSet<String> =
                ranked.into_iter().take(max_keys).map(|(_, k)| k).collect();
            self.choices.retain(|k, _| keys.contains(k));
            self.neg.retain(|(k, _), _| keys.contains(k));
            self.weak.retain(|(k, _), _| keys.contains(k));
            self.words.clear();
            for list in self.choices.values() {
                for c in list {
                    let w = self.words.entry(strip_marks(&c.word)).or_default();
                    *w = w.saturating_add(c.count);
                }
            }
        }
        fn evict_pairs(
            map: &mut HashMap<(String, String), u32>,
            choices: &HashMap<String, Vec<Choice>>,
            max_keys: usize,
        ) {
            if map.len() <= max_keys {
                return;
            }
            let mut ranked: Vec<(bool, u32, (String, String))> = map
                .iter()
                .map(|(kw, &c)| (choices.contains_key(&kw.0), c, kw.clone()))
                .collect();
            ranked.sort_unstable_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| b.1.cmp(&a.1))
                    .then_with(|| a.2.cmp(&b.2))
            });
            let keep: std::collections::HashSet<(String, String)> =
                ranked.into_iter().take(max_keys).map(|(_, _, kw)| kw).collect();
            map.retain(|kw, _| keep.contains(kw));
        }
        evict_pairs(&mut self.weak, &self.choices, max_keys);
        evict_pairs(&mut self.neg, &self.choices, max_keys);
    }

    /// Serialize the model (docs/03 §9.4 snapshot).
    pub fn encode_snapshot(&self, mark: SnapshotMark) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&SNAPSHOT_MAGIC_V2.to_le_bytes());
        out.extend_from_slice(&mark.consumed.to_le_bytes());
        out.extend_from_slice(&mark.prefix_hash.to_le_bytes());
        out.extend_from_slice(&self.clock.to_le_bytes());

        let mut keys: Vec<&String> = self.choices.keys().collect();
        keys.sort();
        let mut body = Vec::new();
        let mut n = 0u32;
        for k in keys {
            let list = &self.choices[k];
            let mut entry = Vec::new();
            if !put_str(&mut entry, k) {
                continue;
            }
            let kept: Vec<&Choice> = list.iter().filter(|c| c.word.len() <= 255).collect();
            entry.push(kept.len() as u8);
            for c in kept {
                put_str(&mut entry, &c.word);
                entry.extend_from_slice(&c.count.to_le_bytes());
                entry.extend_from_slice(&c.last.to_le_bytes());
            }
            body.extend_from_slice(&entry);
            n += 1;
        }
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&body);

        let mut negs: Vec<(&(String, String), &u32)> = self.neg.iter().collect();
        negs.sort();
        let mut body = Vec::new();
        let mut n = 0u32;
        for ((k, w), c) in negs {
            let mut entry = Vec::new();
            if put_str(&mut entry, k) && put_str(&mut entry, w) {
                entry.extend_from_slice(&c.to_le_bytes());
                body.extend_from_slice(&entry);
                n += 1;
            }
        }
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&body);

        let mut words: Vec<(&String, &u32)> = self.words.iter().collect();
        words.sort();
        let mut body = Vec::new();
        let mut n = 0u32;
        for (w, c) in words {
            let mut entry = Vec::new();
            if put_str(&mut entry, w) {
                entry.extend_from_slice(&c.to_le_bytes());
                body.extend_from_slice(&entry);
                n += 1;
            }
        }
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&body);

        let mut weak: Vec<(&(String, String), &u32)> = self.weak.iter().collect();
        weak.sort();
        let mut body = Vec::new();
        let mut n = 0u32;
        for ((k, w), c) in weak {
            let mut entry = Vec::new();
            if put_str(&mut entry, k) && put_str(&mut entry, w) {
                entry.extend_from_slice(&c.to_le_bytes());
                body.extend_from_slice(&entry);
                n += 1;
            }
        }
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&body);

        let sum = fnv64(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        out
    }

    /// Parse a snapshot. `None` for anything malformed (bad magic, checksum or bounds).
    pub fn decode_snapshot(bytes: &[u8]) -> Option<(MemoryUser, SnapshotMark)> {
        if bytes.len() < 8 + 36 {
            return None;
        }
        let (data, sum) = bytes.split_at(bytes.len() - 8);
        let mut s = [0u8; 8];
        s.copy_from_slice(sum);
        if fnv64(data) != u64::from_le_bytes(s) {
            return None;
        }
        let mut r = Reader { b: data, at: 0 };
        let magic = r.u32()?;
        if magic != SNAPSHOT_MAGIC && magic != SNAPSHOT_MAGIC_V2 {
            return None;
        }
        let mark = SnapshotMark {
            consumed: r.u64()?,
            prefix_hash: r.u64()?,
        };
        let mut u = MemoryUser::new();
        u.clock = r.u64()?;
        for _ in 0..r.u32()? {
            let key = r.str()?;
            let n = r.u8()?;
            let mut list = Vec::with_capacity(n as usize);
            for _ in 0..n {
                list.push(Choice {
                    word: r.str()?,
                    count: r.u32()?,
                    last: r.u64()?,
                });
            }
            u.choices.insert(key, list);
        }
        for _ in 0..r.u32()? {
            let k = r.str()?;
            let w = r.str()?;
            u.neg.insert((k, w), r.u32()?);
        }
        for _ in 0..r.u32()? {
            let w = r.str()?;
            u.words.insert(w, r.u32()?);
        }
        if magic == SNAPSHOT_MAGIC_V2 {
            for _ in 0..r.u32()? {
                let k = r.str()?;
                let w = r.str()?;
                u.weak.insert((k, w), r.u32()?);
            }
        }
        (r.at == data.len()).then_some((u, mark))
    }

    /// The model as journal records, for a `.t3learn` export after compaction (docs/03 §9.5): choices
    /// in the order they were last used (so the most recent choice per key stays first), each
    /// repeated `count` times up to `max_repeat`, then the negative evidence.
    pub fn to_records(&self, ts: u32, max_repeat: u32) -> Vec<crate::journal::JournalRecord> {
        use crate::journal::{JournalRecord, KIND_CONFIRM, KIND_NEGATIVE, KIND_WEAK};
        let mut picks: Vec<(u64, &str, &Choice)> = self
            .choices
            .iter()
            .flat_map(|(k, l)| l.iter().map(move |c| (c.last, k.as_str(), c)))
            .collect();
        picks.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)));
        let mut out = Vec::new();
        for (_, key, c) in picks {
            for _ in 0..c.count.clamp(1, max_repeat) {
                if let Some(r) = JournalRecord::new(KIND_CONFIRM, ts, key, &c.word) {
                    out.push(r);
                }
            }
        }
        let mut negs: Vec<(&(String, String), &u32)> = self.neg.iter().collect();
        negs.sort();
        for ((k, w), n) in negs {
            for _ in 0..(*n).clamp(1, max_repeat) {
                if let Some(r) = JournalRecord::new(KIND_NEGATIVE, ts, k, w) {
                    out.push(r);
                }
            }
        }
        let mut weak: Vec<(&(String, String), &u32)> = self.weak.iter().collect();
        weak.sort();
        for ((k, w), n) in weak {
            for _ in 0..(*n).clamp(1, max_repeat) {
                if let Some(r) = JournalRecord::new(KIND_WEAK, ts, k, w) {
                    out.push(r);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sticky_last_choice() {
        let mut u = MemoryUser::new();
        assert_eq!(u.sticky("hala2"), None);
        u.record("hala2", "هلق", 2, true, Some("هلأ"));
        assert_eq!(u.sticky("hala2").as_deref(), Some("هلق"));
        assert!(u.usr("hala2", "هلق") > u.usr("hala2", "هلأ"));
        u.record("hala2", "هلأ", 1, true, Some("هلق"));
        assert_eq!(u.sticky("hala2").as_deref(), Some("هلأ"));
    }

    /// Bug 2026-12 (Owner: "the last choice is not always respected"): a choice that differs from
    /// another candidate only by marks (plain شكرا vs شكراً, الله vs اللّه) must come back exactly.
    #[test]
    fn sticky_keeps_the_chosen_marks() {
        let mut u = MemoryUser::new();
        // U+0634 U+0643 U+0631 U+0627 (+ U+064B tanween): the user picks the plain form
        u.record("shukran", "شكرا", 1, true, Some("شكراً"));
        assert_eq!(u.sticky("shukran").as_deref(), Some("شكرا"));
        u.record("shukran", "شكراً", 1, true, Some("شكرا"));
        assert_eq!(u.sticky("shukran").as_deref(), Some("شكراً"));
        // Scores are per base form: both choices count for شكرا.
        assert!(u.usr("shukran", "شكرا") > u.usr("shukran", "شكور"));
        // U+0627 U+0644 U+0644 (U+0651) U+0647: plain chosen over the styled top
        u.record("allah", "الله", 1, true, Some("اللّه"));
        assert_eq!(u.sticky("allah").as_deref(), Some("الله"));
    }

    #[test]
    fn snapshot_round_trips_and_rejects_corruption() {
        let mut u = MemoryUser::new();
        u.record("hala2", "هلق", 2, true, Some("هلأ")); // U+0647 U+0644 U+0642 / U+0647 U+0644 U+0623
        u.record("7abibi", "حبيبي", 0, false, None);
        u.record("hello", RAW_LATIN, 1, true, Some("هلو"));
        let mark = SnapshotMark {
            consumed: 384,
            prefix_hash: 7,
        };
        let bytes = u.encode_snapshot(mark);
        let (v, m) = MemoryUser::decode_snapshot(&bytes).expect("valid snapshot");
        assert_eq!(m, mark);
        for (k, w) in [
            ("hala2", "هلق"),
            ("hala2", "هلأ"),
            ("7abibi", "حبيبي"),
            ("hello", "هلو"),
        ] {
            assert_eq!(v.usr(k, w), u.usr(k, w), "{k} {w}");
        }
        assert_eq!(v.sticky("hello").as_deref(), Some(RAW_LATIN));
        assert_eq!(v.encode_snapshot(mark), bytes); // deterministic
        let mut bad = bytes.clone();
        bad[20] ^= 1;
        assert!(MemoryUser::decode_snapshot(&bad).is_none());
        assert!(MemoryUser::decode_snapshot(&bytes[..bytes.len() - 1]).is_none());
    }

    #[test]
    fn evict_keeps_the_most_recent_keys() {
        let mut u = MemoryUser::new();
        for i in 0..10 {
            u.record(&format!("k{i}"), "كلمة", 0, false, None); // U+0643 U+0644 U+0645 U+0629
        }
        u.record("k0", "كلمة", 0, false, None); // k0 is the most recent now
        u.evict(3);
        assert!(u.sticky("k0").is_some() && u.sticky("k9").is_some() && u.sticky("k8").is_some());
        assert!(u.sticky("k1").is_none());
    }

    #[test]
    fn evict_exact_count_on_equal_weak_votes_and_boundaries() {
        // 50,001 equally weighted weak votes, no explicit choices -> exactly 50,000 remain.
        let mut u = MemoryUser::new();
        for i in 0..50_001u32 {
            u.record_weak(&format!("k{i:05}"), "كلمة");
        }
        u.evict(50_000);
        assert_eq!(u.weak_votes().len(), 50_000, "equal-weight weak votes must keep exact limit");

        // Boundary: N == limit leaves all entries untouched.
        u.evict(50_000);
        assert_eq!(u.weak_votes().len(), 50_000);

        // Mixed explicit + weak votes: explicit keys' weak votes survive over unchosen weak votes.
        let mut m = MemoryUser::new();
        m.record("explicit", "كلمة", 0, false, None);
        m.record_weak("explicit", "كلمة");
        for i in 0..5 {
            m.record_weak(&format!("w{i}"), "كلمة");
        }
        m.evict(3);
        let kept_weak: Vec<String> = m.weak_votes().into_iter().map(|(k, _, _)| k).collect();
        assert_eq!(kept_weak.len(), 3);
        assert!(kept_weak.contains(&"explicit".to_string()), "explicit key weak vote must be retained: {kept_weak:?}");

        // Same equal-weight guarantee for negative evidence.
        let mut n = MemoryUser::new();
        for i in 0..10u32 {
            n.record_negative(&format!("n{i}"), "كلمة");
        }
        n.evict(5);
        assert_eq!(n.negatives().len(), 5);
    }

    /// Kanmli: personal learning wins over the base, key by key; elsewhere the base applies.
    #[test]
    fn layered_base_under_personal() {
        let mut base = MemoryUser::new();
        base.record("9dim", "قديم", 0, false, None); // U+0642 U+062F U+064A U+0645
        base.record("bard", "بارد", 0, false, None); // U+0628 U+0627 U+0631 U+062F
        let mut personal = MemoryUser::new();
        let l = Layered { layers: &[&personal, &base] };
        assert_eq!(l.sticky("9dim").as_deref(), Some("قديم"));
        assert!(l.usr("9dim", "قديم") > 0.0);
        // A weak vote does not override the base.
        personal.record_weak("9dim", "قديم");
        let l = Layered { layers: &[&personal, &base] };
        assert_eq!(l.sticky("9dim").as_deref(), Some("قديم"));
        // A personal choice does, and the base no longer adds to that key.
        personal.record("9dim", "قدم", 1, true, Some("قديم")); // U+0642 U+062F U+0645
        let l = Layered { layers: &[&personal, &base] };
        assert_eq!(l.sticky("9dim").as_deref(), Some("قدم"));
        assert_eq!(l.usr("9dim", "قديم"), personal.usr("9dim", "قديم"));
        // Rejecting the base's word without choosing another removes it from first place.
        personal.record_negative("bard", "بارد");
        let l = Layered { layers: &[&personal, &base] };
        assert_eq!(l.sticky("bard"), None);
        // Forgetting the personal choice brings the base back.
        personal.forget("9dim", "قدم");
        let l = Layered { layers: &[&personal, &base] };
        assert_eq!(l.sticky("9dim").as_deref(), Some("قديم"));

        // Kanmli: a third layer (default words) applies only where neither layer above decided.
        let mut words = MemoryUser::new();
        words.record("9dim", "قدم", 0, false, None); // U+0642 U+062F U+0645
        words.record("lila", "ليلة", 0, false, None); // U+0644 U+064A U+0644 U+0629
        words.record("bard", "برد", 0, false, None); // U+0628 U+0631 U+062F
        let l = Layered { layers: &[&personal, &base, &words] };
        assert_eq!(l.sticky("lila").as_deref(), Some("ليلة"));
        assert!(l.usr("lila", "ليلة") > 0.0);
        assert_eq!(l.sticky("9dim").as_deref(), Some("قديم"), "the base wins over the default words");
        assert_eq!(l.usr("9dim", "قدم"), personal.usr("9dim", "قدم") + base.usr("9dim", "قدم"));
        assert_eq!(l.sticky("bard"), None, "the personal rejection still decides bard");
        personal.record_negative("lila", "ليلة");
        let l = Layered { layers: &[&personal, &base, &words] };
        assert_eq!(l.sticky("lila"), None, "a rejected default word is not put first");
    }

    #[test]
    fn records_replay_to_the_same_choices() {
        let mut u = MemoryUser::new();
        u.record("ahlan", "أهلا", 0, false, None); // U+0623 U+0647 U+0644 U+0627
        u.record("ahlan", "اهلا", 1, true, Some("أهلا")); // later choice wins the sticky slot
        let mut v = MemoryUser::new();
        for r in u.to_records(0, 16) {
            let (l, a) = (r.latin_str().unwrap(), r.arabic_str().unwrap());
            match r.kind {
                crate::journal::KIND_CHOOSE | crate::journal::KIND_CONFIRM => {
                    v.record(l, a, 0, false, None)
                }
                _ => v.record_negative(l, a),
            }
        }
        assert_eq!(v.sticky("ahlan"), u.sticky("ahlan"));
        assert!(v.usr("ahlan", "اهلا") > v.usr("ahlan", "أهلا"));
    }
}
