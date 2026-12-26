//! Writing profiles: how one person writes, saved as a small text file that can become the base layer
//! under someone's personal learning (`t3a_engine::user::Layered`).
//!
//! A profile holds only what differs from the stock engine: the words the person picked or corrected
//! for a Latin spelling (their own words included), the words they turned down, the spellings they
//! keep in Latin letters, and plain-Space votes repeated often enough. No times, no surrounding text,
//! nothing about where or when anything was typed.
//!
//! File format (UTF-8 text, one entry per line, tab-separated; `#` lines are notes):
//!
//! ```text
//! Kanmli writing profile<TAB>1
//! name<TAB>My writing
//! 9dim<TAB>قديم<TAB>chosen<TAB>2
//! hello<TAB>-<TAB>latin<TAB>1
//! ```
//!
//! Columns: Latin spelling, Arabic word (`-` for `latin`; a name or set phrase of up to three words
//! has single spaces between them), how it was learned, strength 1–3.

use std::collections::BTreeMap;
use t3a_engine::arabic::strip_marks;
use t3a_engine::user::{MemoryUser, UserScorer, RAW_LATIN};

pub const HEADER: &str = "Kanmli writing profile";
/// The header of profiles saved by version 0.3, under the project's earlier name. Same format.
pub const HEADER_V03: &str = "LocalYamli writing profile";
pub const VERSION: u32 = 1;
/// The file extension (`.lyprofile` files saved by version 0.3 load too).
pub const EXTENSION: &str = "kanmli";
/// Plain-Space votes go into a profile only from this many on, and only when the person never
/// corrected, rejected or chose another word for that spelling.
pub const OFTEN_MIN: u32 = 3;
pub const MAX_STRENGTH: u32 = 3;
/// The engine keeps at most this many choices per spelling.
const MAX_CHOICES: usize = 4;
const MAX_KEY_BYTES: usize = 32;
const MAX_WORD_BYTES: usize = 84;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    /// Picked from the list or corrected afterwards.
    Chosen,
    /// The spelling is kept in Latin letters.
    Latin,
    /// Accepted as the first suggestion at least `OFTEN_MIN` times, never changed.
    Often,
    /// Turned down for this spelling.
    Rejected,
}

impl How {
    pub fn code(self) -> &'static str {
        match self {
            How::Chosen => "chosen",
            How::Latin => "latin",
            How::Often => "often",
            How::Rejected => "rejected",
        }
    }

    fn parse(s: &str) -> Option<How> {
        Some(match s {
            "chosen" => How::Chosen,
            "latin" => How::Latin,
            "often" => How::Often,
            "rejected" => How::Rejected,
            _ => return None,
        })
    }

    fn is_choice(self) -> bool {
        matches!(self, How::Chosen | How::Latin)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Empty for `How::Latin`.
    pub word: String,
    pub how: How,
    pub strength: u32,
}

/// Entries by Latin spelling. Within a spelling: choices in order of preference (the first comes
/// first in the list), then `often`, then `rejected`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub keys: BTreeMap<String, Vec<Entry>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub entries: usize,
    pub chosen: usize,
    pub latin: usize,
    pub often: usize,
    pub rejected: usize,
}

fn is_valid_key(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= MAX_KEY_BYTES
        && !k.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// One Arabic word, or a name or set phrase of up to three words with single spaces between them,
/// as in the default word list (`words::is_arabic_text`): a pick of a listed word goes into a profile.
fn is_valid_word(w: &str) -> bool {
    w.len() <= MAX_WORD_BYTES && w.split(' ').count() <= 3 && w.split(' ').all(crate::learn::is_arabic_word)
}

/// Sort a spelling's entries into the documented order, keeping the order of choices.
fn normalize_key(entries: &mut Vec<Entry>) {
    entries.sort_by_key(|e| match e.how {
        How::Chosen | How::Latin => 0,
        How::Often => 1,
        How::Rejected => 2,
    });
    let mut choices = 0;
    entries.retain(|e| {
        if e.how.is_choice() {
            choices += 1;
            choices <= MAX_CHOICES
        } else {
            true
        }
    });
}

impl Profile {
    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for e in self.keys.values().flatten() {
            c.entries += 1;
            match e.how {
                How::Chosen => c.chosen += 1,
                How::Latin => c.latin += 1,
                How::Often => c.often += 1,
                How::Rejected => c.rejected += 1,
            }
        }
        c
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Parse a profile file. Returns the profile and the number of lines skipped because they were
    /// not valid entries. Errors: not a profile, or made by a newer version.
    pub fn parse(text: &str) -> Result<(Profile, usize), String> {
        let mut lines = text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
        let header = lines.next().unwrap_or("");
        let mut h = header.split('\t');
        if !matches!(h.next().map(str::trim), Some(HEADER | HEADER_V03)) {
            return Err("this is not a Kanmli writing profile".into());
        }
        let version: u32 = h.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        if version == 0 {
            return Err("this writing profile has no version".into());
        }
        if version > VERSION {
            return Err("this writing profile was made by a newer version of Kanmli".into());
        }
        let mut p = Profile::default();
        let mut skipped = 0;
        for line in lines {
            let f: Vec<&str> = line.split('\t').map(str::trim).collect();
            if f.len() == 2 && f[0] == "name" {
                p.name = f[1].chars().filter(|c| !c.is_control()).take(80).collect();
                continue;
            }
            let entry = (f.len() == 4)
                .then(|| {
                    let how = How::parse(f[2])?;
                    let strength: u32 = f[3].parse().ok().filter(|&s| s > 0)?;
                    let key = f[0].to_string();
                    let word = if how == How::Latin { String::new() } else { f[1].to_string() };
                    let ok = is_valid_key(&key) && (how == How::Latin || is_valid_word(&word));
                    ok.then_some((key, Entry { word, how, strength: strength.min(MAX_STRENGTH) }))
                })
                .flatten();
            let Some((key, e)) = entry else {
                skipped += 1;
                continue;
            };
            let list = p.keys.entry(key).or_default();
            match list.iter_mut().find(|x| x.how == e.how && x.word == e.word) {
                Some(x) => x.strength = x.strength.max(e.strength),
                None => list.push(e),
            }
        }
        for list in p.keys.values_mut() {
            normalize_key(list);
        }
        Ok((p, skipped))
    }

    /// The file text.
    pub fn write(&self) -> String {
        let c = self.counts();
        let mut out = String::new();
        out.push_str("# Kanmli writing profile: how one person writes Arabic in Latin letters.\n");
        out.push_str(&format!(
            "# {} entries: {} chosen, {} often, {} rejected, {} kept in Latin.\n",
            c.entries, c.chosen, c.often, c.rejected, c.latin
        ));
        out.push_str("# One entry per line: Latin spelling, Arabic word, how it was learned, strength (1-3), separated by tabs.\n");
        out.push_str("#   chosen   = picked from the list or corrected afterwards (the first one listed for a spelling comes first)\n");
        out.push_str(&format!(
            "#   often    = accepted as the first suggestion at least {OFTEN_MIN} times and never changed\n"
        ));
        out.push_str("#   rejected = turned down for this spelling\n");
        out.push_str("#   latin    = this spelling stays in Latin letters (the Arabic column is -)\n");
        out.push_str("# To leave an entry out, delete its line. Lines starting with # are notes.\n");
        out.push_str(&format!("{HEADER}\t{VERSION}\n"));
        if !self.name.is_empty() {
            out.push_str(&format!("name\t{}\n", self.name));
        }
        for (k, list) in &self.keys {
            for e in list {
                let w = if e.how == How::Latin { "-" } else { e.word.as_str() };
                out.push_str(&format!("{k}\t{w}\t{}\t{}\n", e.how.code(), e.strength));
            }
        }
        out
    }

    /// The note at the top of the listing for the person who saved the profile.
    pub fn note_for_owner(file_name: &str) -> String {
        format!(
            "This listing is for reading. To leave an entry out before you share, open “{file_name}” in TextEdit,\n\
             delete that entry's line and save. The profile is plain text with one entry per line.\n"
        )
    }

    /// The note at the top of the listing that goes with a packaged copy.
    pub const NOTE_FOR_RECIPIENT: &'static str = "This copy of Kanmli uses these entries as its base. What you choose yourself goes on top\n\
         and wins; to stop using the base, choose “Remove the base…” in the Kanmli menu.\n";

    /// A listing to read: what is inside, grouped by how it was learned. `note` follows the counts.
    /// `in_dictionary` tells the person's own words apart.
    pub fn listing(&self, note: &str, in_dictionary: &dyn Fn(&str) -> bool) -> String {
        let c = self.counts();
        let mut own = Vec::new();
        let mut groups: [Vec<String>; 4] = Default::default();
        for (k, list) in &self.keys {
            for (i, e) in list.iter().enumerate() {
                let first = e.how == How::Chosen
                    && list.iter().filter(|x| x.how.is_choice()).count() > 1
                    && i == 0;
                let line = match e.how {
                    How::Latin => format!("  {k}  →  (kept in Latin)"),
                    _ => format!(
                        "  {k}  →  {}{}{}",
                        e.word,
                        if first { "   (comes first)" } else { "" },
                        if e.strength > 1 { format!("   ×{}", e.strength) } else { String::new() }
                    ),
                };
                if e.how == How::Chosen && !in_dictionary(&e.word) {
                    own.push(line);
                    continue;
                }
                groups[match e.how {
                    How::Chosen => 0,
                    How::Often => 1,
                    How::Rejected => 2,
                    How::Latin => 3,
                }]
                .push(line);
            }
        }
        let mut out = String::new();
        let title = if self.name.is_empty() { "writing profile".to_string() } else { format!("“{}”", self.name) };
        out.push_str(&format!("Kanmli writing profile {title}\n\n"));
        out.push_str(&format!(
            "{} entries: {} chosen ({} of them your own words, not in the dictionary), {} accepted often, {} rejected, {} kept in Latin.\n",
            c.entries, c.chosen, own.len(), c.often, c.rejected, c.latin
        ));
        out.push_str("Nothing else is in the profile: no dates, no sentences, nothing about where anyone typed.\n");
        out.push_str(note);
        let sections = [
            ("Your own words (not in Kanmli's dictionary)", own),
            ("Chosen: picked from the list or corrected afterwards", std::mem::take(&mut groups[0])),
            (
                "Accepted often: the first suggestion, accepted at least 3 times and never changed",
                std::mem::take(&mut groups[1]),
            ),
            ("Rejected for this spelling", std::mem::take(&mut groups[2])),
            ("Kept in Latin letters", std::mem::take(&mut groups[3])),
        ];
        for (title, lines) in sections {
            if lines.is_empty() {
                continue;
            }
            out.push_str(&format!("\n{title} ({})\n", lines.len()));
            for l in lines {
                out.push_str(&l);
                out.push('\n');
            }
        }
        out
    }

    /// The profile as a user model (for the base layer).
    pub fn to_memory_user(&self) -> MemoryUser {
        let mut u = MemoryUser::new();
        for (k, list) in &self.keys {
            // Choices oldest first, so the first listed ends up the most recent (the preferred one).
            for e in list.iter().filter(|e| e.how.is_choice()).rev() {
                let w = if e.how == How::Latin { RAW_LATIN } else { e.word.as_str() };
                for _ in 0..e.strength {
                    u.record(k, w, 0, false, None);
                }
            }
            for e in list.iter().filter(|e| e.how == How::Often) {
                for _ in 0..e.strength * OFTEN_MIN {
                    u.record_weak(k, &e.word);
                }
            }
            for e in list.iter().filter(|e| e.how == How::Rejected) {
                for _ in 0..e.strength {
                    u.record_negative(k, &e.word);
                }
            }
        }
        u
    }

    /// `mine` laid over `self`: for a spelling where `mine` picked, corrected, rejected or kept the
    /// Latin, its entries replace this profile's; `often` entries are added.
    pub fn merged_with(&self, mine: &Profile) -> Profile {
        let mut out = self.clone();
        for (k, list) in &mine.keys {
            if list.iter().any(|e| e.how != How::Often) {
                out.keys.insert(k.clone(), list.clone());
            } else {
                let target = out.keys.entry(k.clone()).or_default();
                for e in list {
                    match target.iter_mut().find(|x| x.how == e.how && x.word == e.word) {
                        Some(x) => x.strength = x.strength.max(e.strength),
                        None => target.push(e.clone()),
                    }
                }
                normalize_key(target);
            }
        }
        if !mine.name.is_empty() {
            out.name = mine.name.clone();
        }
        out
    }

    /// What `user` learned that differs from the stock engine, as a profile. `stock_tops(key)` gives the
    /// stock engine's first suggestion for that spelling in Darija and in standard Arabic. A
    /// spelling whose preferred word the stock engine already puts first in both is left out (it adds
    /// nothing), unless `base` has something for that spelling (then it overrides the base).
    pub fn from_user(
        user: &MemoryUser,
        base: Option<&Profile>,
        stock_tops: &mut dyn FnMut(&str) -> [Option<String>; 2],
    ) -> Profile {
        let mut negs: BTreeMap<String, Vec<(String, u32)>> = BTreeMap::new();
        for (k, w, n) in user.negatives() {
            negs.entry(k).or_default().push((w, n));
        }
        let mut weak: BTreeMap<String, Vec<(String, u32)>> = BTreeMap::new();
        for (k, w, n) in user.weak_votes() {
            weak.entry(k).or_default().push((w, n));
        }
        let choices: BTreeMap<String, Vec<(String, u32)>> = user.choices_by_key().into_iter().collect();
        let mut keys: Vec<&String> = choices.keys().chain(negs.keys()).chain(weak.keys()).collect();
        keys.sort();
        keys.dedup();

        let mut out = Profile::default();
        for key in keys {
            if !is_valid_key(key) {
                continue;
            }
            let in_base = base.is_some_and(|b| b.keys.contains_key(key.as_str()));
            let mut tops: Option<[Option<String>; 2]> = None;
            let mut top = |k: &str| tops.get_or_insert_with(|| stock_tops(k)).clone();
            let mut list: Vec<Entry> = Vec::new();
            let key_negs = negs.get(key.as_str()).cloned().unwrap_or_default();

            if let Some(cs) = choices.get(key.as_str()) {
                let preferred = user.sticky(key);
                let redundant = !in_base
                    && preferred.as_deref().is_some_and(|p| {
                        p != RAW_LATIN && top(key).iter().all(|t| t.as_deref() == Some(p))
                    });
                if redundant {
                    continue;
                }
                for (w, n) in cs.iter().take(MAX_CHOICES) {
                    let e = if w == RAW_LATIN {
                        Entry { word: String::new(), how: How::Latin, strength: (*n).clamp(1, MAX_STRENGTH) }
                    } else if is_valid_word(w) {
                        Entry { word: w.clone(), how: How::Chosen, strength: (*n).clamp(1, MAX_STRENGTH) }
                    } else {
                        continue;
                    };
                    list.push(e);
                }
                for (w, n) in &key_negs {
                    if is_valid_word(w) {
                        list.push(Entry { word: w.clone(), how: How::Rejected, strength: (*n).clamp(1, MAX_STRENGTH) });
                    }
                }
            } else {
                // Rejections alone matter when they push down the stock engine's first word (or the base's).
                for (w, n) in &key_negs {
                    let matters = in_base
                        || top(key).iter().flatten().any(|t| strip_marks(t) == *w);
                    if matters && is_valid_word(w) {
                        list.push(Entry { word: w.clone(), how: How::Rejected, strength: (*n).clamp(1, MAX_STRENGTH) });
                    }
                }
            }

            // Plain-Space votes: repeated, never contradicted, and not what the stock engine shows first.
            for (w, n) in weak.get(key.as_str()).into_iter().flatten() {
                let contradicted = user.negative_count(key, w) > 0
                    || choices
                        .get(key.as_str())
                        .is_some_and(|cs| cs.iter().any(|(c, _)| strip_marks(c) != *w));
                let already = list.iter().any(|e| e.how == How::Chosen && strip_marks(&e.word) == *w);
                if *n < OFTEN_MIN || contradicted || already || !is_valid_word(w) {
                    continue;
                }
                let stock_first = top(key).iter().all(|t| t.as_deref().map(strip_marks).as_deref() == Some(w.as_str()));
                if stock_first && !in_base {
                    continue;
                }
                list.push(Entry {
                    word: w.clone(),
                    how: How::Often,
                    strength: (n / OFTEN_MIN).clamp(1, MAX_STRENGTH),
                });
            }
            if !list.is_empty() {
                normalize_key(&mut list);
                out.keys.insert(key.clone(), list);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_write_round_trip_and_lenient_lines() {
        let text = "\u{feff}# note\nKanmli writing profile\t1\nname\tMy writing\n\
                    9dim\tقديم\tchosen\t2\n9dim\tقدم\trejected\t1\nhello\t-\tlatin\t5\n\
                    bad line\nx\tabc\tchosen\t1\nzz\tزوين\toften\t0\nkifach\tكيفاش\tchosen\t1\n";
        let (p, skipped) = Profile::parse(text).unwrap();
        assert_eq!(skipped, 3); // "bad line", Latin as the word, strength 0
        assert_eq!(p.name, "My writing");
        let c = p.counts();
        assert_eq!((c.entries, c.chosen, c.rejected, c.latin), (4, 2, 1, 1));
        assert_eq!(p.keys["hello"][0].strength, MAX_STRENGTH);
        let (q, s2) = Profile::parse(&p.write()).unwrap();
        assert_eq!((q, s2), (p.clone(), 0));
        assert!(Profile::parse("hello\nworld").is_err());
        assert!(Profile::parse("Kanmli writing profile\t9\n").is_err());
        // Profiles saved by version 0.3 still load.
        let (old, _) = Profile::parse("LocalYamli writing profile\t1\n9dim\tقديم\tchosen\t2\n").unwrap();
        assert_eq!(old.counts().chosen, 1);
        assert!(old.write().contains(&format!("{HEADER}\t1\n")));
        // The model built from it prefers the first choice and remembers the rejection.
        let u = p.to_memory_user();
        assert_eq!(u.sticky("9dim").as_deref(), Some("قديم"));
        assert_eq!(u.negative_count("9dim", "قدم"), 1);
        assert_eq!(u.sticky("hello").as_deref(), Some(RAW_LATIN));
    }

    /// A person may pick a word of the default list, and a base may hold one: a profile takes every
    /// word the list takes (the Moroccan ݣ, names and set phrases of up to three words).
    #[test]
    fn a_profile_takes_every_word_of_the_default_list() {
        let (words, problems) = crate::words::Words::parse(include_str!("../../data/default-words.tsv"));
        assert!(problems.is_empty() && !words.rows.is_empty(), "{problems:?}");
        let mut text = format!("{HEADER}\t{VERSION}\n");
        for r in &words.rows {
            text.push_str(&format!("{}\t{}\tchosen\t1\n", r.key, r.arabic));
        }
        let (p, skipped) = Profile::parse(&text).unwrap();
        let refused: Vec<&str> = words
            .rows
            .iter()
            .filter(|r| !p.keys.get(&r.key).is_some_and(|l| l.iter().any(|e| e.word == r.arabic)))
            .map(|r| r.latin.as_str())
            .collect();
        assert!(refused.is_empty() && skipped == 0, "refused: {refused:?}");
        assert_eq!(Profile::parse(&p.write()).unwrap(), (p.clone(), 0), "and they are read back");
        assert_eq!(p.to_memory_user().sticky("machaallah").as_deref(), Some("ما شاء الله"));
        // Still refused: more than three words, two spaces, a space at an end, Latin, digits.
        let bad = "a\tواحد جوج تلاتة ربعة\tchosen\t1\nb\tعبد  الله\tchosen\t1\nc\tعبد الله \tchosen\t1\n\
                   d\tعبد allah\tchosen\t1\ne\tعبد 2\tchosen\t1\n";
        let (q, skipped) = Profile::parse(&format!("{HEADER}\t{VERSION}\n{bad}")).unwrap();
        assert_eq!((q.keys.len(), skipped), (1, 4), "{:?}", q.keys); // "c" is trimmed, like every field
    }

    #[test]
    fn first_listed_choice_comes_first_and_merge_prefers_mine() {
        let (base, _) = Profile::parse(
            "Kanmli writing profile\t1\nk\tكلب\tchosen\t1\nk\tقلب\tchosen\t3\nz\tزين\tchosen\t1\n",
        )
        .unwrap();
        assert_eq!(base.to_memory_user().sticky("k").as_deref(), Some("كلب"));
        let (mine, _) =
            Profile::parse("Kanmli writing profile\t1\nk\tقلب\tchosen\t1\nz\tزوين\toften\t1\n").unwrap();
        let m = base.merged_with(&mine);
        assert_eq!(m.keys["k"].len(), 1);
        assert_eq!(m.keys["z"].len(), 2); // often is added to the base's choice
        assert_eq!(m.to_memory_user().sticky("z").as_deref(), Some("زين"));
    }

    #[test]
    fn from_user_keeps_differences_only() {
        let mut u = MemoryUser::new();
        u.record("9dim", "قديم", 1, true, Some("قدم")); // differs from the stock first word
        u.record("salam", "سلام", 0, false, None); // what the stock engine shows first
        for _ in 0..3 {
            u.record_weak("bghit", "بغيت"); // stock first: left out
            u.record_weak("wach", "واش"); // stock first in Darija only: kept as "often"
        }
        u.record_weak("zwin", "زوين"); // only once: left out
        u.record("hello", RAW_LATIN, 1, true, Some("هلو"));
        let mut tops = |k: &str| -> [Option<String>; 2] {
            match k {
                "9dim" => [Some("قدم".into()), Some("قدم".into())],
                "salam" => [Some("سلام".into()), Some("سلام".into())],
                "bghit" => [Some("بغيت".into()), Some("بغيت".into())],
                "wach" => [Some("واش".into()), Some("وش".into())],
                _ => [Some("هلو".into()), Some("هلو".into())],
            }
        };
        let p = Profile::from_user(&u, None, &mut tops);
        let keys: Vec<&str> = p.keys.keys().map(String::as_str).collect();
        assert_eq!(keys, ["9dim", "hello", "wach"]);
        assert_eq!(p.keys["9dim"][1], Entry { word: "قدم".into(), how: How::Rejected, strength: 1 });
        assert_eq!(p.keys["wach"][0].how, How::Often);
        // With a base that has "salam", the personal choice is kept: it overrides the base.
        let (base, _) = Profile::parse("Kanmli writing profile\t1\nsalam\tصلام\tchosen\t1\n").unwrap();
        let p = Profile::from_user(&u, Some(&base), &mut tops);
        assert!(p.keys.contains_key("salam"));
    }
}
