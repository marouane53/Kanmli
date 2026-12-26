//! Kanmli's learning policy, on top of the engine's user store:
//!
//! - a plain Space on the top word is a *weak* vote; it waits in memory (`Pending`) until the word
//!   leaves the correction window, so a correction, a reopen or a deletion right after cancels it;
//! - an explicit pick or a correction is a *confirmed* choice (full weight, can become the sticky
//!   choice) with negative evidence for the word it replaced;
//! - confirmed pairs are aligned with the engine's rules to learn spelling habits (`Habits`).
//!
//! Nothing here keeps text: only (Latin key, Arabic word) pairs, in memory or in the user store.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A weak vote is written once its word is this many commits old …
pub const WINDOW_COMMITS: usize = 8;
/// … or this old.
pub const WINDOW_TIME: Duration = Duration::from_secs(120);

/// Habit blend: at most this share of a chunk's probability, half of it after `HABIT_K` alignments.
/// **Off (0.0) in this release.** The simulation (`examples/habits_sim.rs`: corrections on one half of
/// the Darija list, accuracy on the other half) showed no reliable gain: +0 and +1 word of 91 at 0.3,
/// and losses from 0.8 on. The remaining misses are lexical, which a bounded spelling prior cannot
/// flip. The machinery stays, tested, for when real usage data can tune it.
pub const HABIT_BETA_MAX: f32 = 0.0;
pub const HABIT_K: f32 = 3.0;
/// Experiment hook (dev only): `KANMLI_HABIT_BETA` / `KANMLI_HABIT_K` override the two above.
pub fn habit_params() -> (f32, f32) {
    #[cfg(debug_assertions)]
    {
        let env = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(d);
        let beta = env("KANMLI_HABIT_BETA", HABIT_BETA_MAX);
        let k = env("KANMLI_HABIT_K", HABIT_K);
        let beta = if beta.is_finite() { beta.clamp(0.0, 1.0) } else { HABIT_BETA_MAX };
        let k = if k.is_finite() { k.max(1e-3) } else { HABIT_K };
        (beta, k)
    }
    #[cfg(not(debug_assertions))]
    {
        (HABIT_BETA_MAX, HABIT_K)
    }
}

/// One confirmed word counts at most this many times in the habits.
pub const HABIT_MAX_REPEAT: u32 = 3;

#[derive(Clone, Debug)]
pub struct Pending {
    pub key: String,
    pub word: String,
    pub base: String,
    pub at: Instant,
}

#[derive(Default)]
pub struct Learner {
    pub pending: VecDeque<Pending>,
}

impl Learner {
    pub fn queue(&mut self, key: &str, word: &str) {
        self.pending.push_back(Pending {
            key: key.to_string(),
            word: word.to_string(),
            base: t3a_engine::arabic::strip_marks(word),
            at: Instant::now(),
        });
    }

    /// Remove the pending weak vote for (key, word); true if at least one matching vote was removed.
    pub fn cancel(&mut self, key: &str, word: &str) -> bool {
        let base = t3a_engine::arabic::strip_marks(word);
        let before = self.pending.len();
        // Only the most recent one: the same word typed twice keeps its earlier vote.
        if let Some(i) = self
            .pending
            .iter()
            .rposition(|p| p.key == key && p.base == base)
        {
            self.pending.remove(i);
        }
        self.pending.len() < before
    }

    /// Weak votes old enough to be written (all of them with `all`).
    pub fn take_settled(&mut self, all: bool) -> Vec<Pending> {
        let mut out = Vec::new();
        while let Some(p) = self.pending.front() {
            if all || self.pending.len() > WINDOW_COMMITS || p.at.elapsed() >= WINDOW_TIME {
                out.push(self.pending.pop_front().unwrap());
            } else {
                break;
            }
        }
        out
    }
}

/// Arabic letters only (marks allowed; no tatweel, spaces, digits, Latin or punctuation).
/// Includes Arabic Supplement letters (U+0750–U+077F, such as Moroccan ݣ).
pub fn is_arabic_word(s: &str) -> bool {
    let base = t3a_engine::arabic::strip_marks(s);
    !base.is_empty() && base.chars().all(crate::words::is_letter)
}

/// Levenshtein distance over characters.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Maximum byte length of a stored word (`JournalRecord::arabic`).
const MAX_WORD_BYTES: usize = 84;

/// A correction is learned only when the final word is Arabic and close to the one it replaces:
/// at most 1 edit for words up to 3 letters, 2 up to 7, 3 beyond.
pub fn is_plausible_correction(wrong: &str, fin: &str) -> bool {
    let (w, f) = (
        t3a_engine::arabic::strip_marks(wrong),
        t3a_engine::arabic::strip_marks(fin),
    );
    if w == f || w.len() > MAX_WORD_BYTES || f.len() > MAX_WORD_BYTES || !is_arabic_word(&f) || !is_arabic_word(&w) {
        return false;
    }
    let (wl, fl) = (w.chars().count(), f.chars().count());
    let len = wl.max(fl);
    let allowed = if len <= 3 {
        1
    } else if len <= 7 {
        2
    } else {
        3
    };
    wl.abs_diff(fl) <= allowed && edit_distance(&w, &f) <= allowed
}

/// Letters to offer for 1–2 Latin characters typed inside an Arabic word, after the engine's own
/// readings (so a Latin chunk the engine does not know still gets these).
pub fn letter_table(latin: &str) -> &'static [&'static str] {
    match latin.to_lowercase().as_str() {
        "a" => &["ا", "ى", "أ", "ع", "ة"],
        "aa" => &["ا", "آ", "عا"],
        "e" => &["ي", "ا", "ع"],
        "i" | "ii" | "ee" => &["ي", "إ", "ا"],
        "o" | "u" | "ou" | "oo" | "uu" => &["و", "ؤ"],
        "t" => &["ت", "ط", "ة"],
        "s" => &["س", "ص"],
        "d" => &["د", "ض"],
        "h" => &["ه", "ح", "ة"],
        "z" => &["ز", "ظ"],
        "th" => &["ث", "ذ"],
        "dh" => &["ذ", "ض", "ظ"],
        "2" => &["ء", "أ", "إ", "ؤ", "ئ"],
        "3" => &["ع"],
        "7" => &["ح"],
        "9" => &["ق", "ص"],
        "5" => &["خ"],
        "8" => &["غ", "ق"],
        "6" => &["ط"],
        "k" => &["ك"],
        "g" => &["ڭ", "ك", "ج", "ق"],
        "ch" | "sh" | "x" => &["ش"],
        "kh" => &["خ"],
        "gh" => &["غ"],
        "q" => &["ق"],
        "l" => &["ل"],
        "m" => &["م"],
        "n" => &["ن"],
        "r" => &["ر"],
        "b" => &["ب"],
        "f" => &["ف"],
        "j" => &["ج"],
        "w" => &["و"],
        "y" => &["ي", "ى"],
        "v" => &["ڤ", "ف"],
        "p" => &["پ", "ب"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_and_guards() {
        assert_eq!(edit_distance("برد", "بارد"), 1);
        assert_eq!(edit_distance("", "ab"), 2);
        assert!(is_plausible_correction("برد", "بارد"));
        assert!(is_plausible_correction("الوليد", "الوالد"));
        assert!(!is_plausible_correction("برد", "برد"));
        assert!(!is_plausible_correction("برد", "كتاب جديد"));
        assert!(!is_plausible_correction("برد", "bard"));
        assert!(!is_plausible_correction("قال", "مكتوب"));
        assert!(!is_plausible_correction("برد", "برد2"));
        assert!(is_arabic_word("ڭال"));
        assert!(is_arabic_word("نݣليزية"));
        assert!(!is_arabic_word("بـرد"));
    }

    #[test]
    fn pending_weak_votes_settle_or_cancel() {
        let mut l = Learner::default();
        l.queue("bared", "برد");
        assert!(l.take_settled(false).is_empty());
        assert!(l.cancel("bared", "برد"));
        assert!(!l.cancel("bared", "برد"));
        for i in 0..=WINDOW_COMMITS {
            l.queue(&format!("k{i}"), "كلمة");
        }
        let s = l.take_settled(false);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].key, "k0");
        assert_eq!(l.take_settled(true).len(), WINDOW_COMMITS);
    }
}
