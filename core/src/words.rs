//! The default word list: everyday words and names that ship with Kanmli (`data/default-words.tsv`,
//! checked when the app is built). It is the lowest learned layer: the stock model, then these words,
//! then a base writing profile, then the person's own learning (`t3a_engine::user::Layered`). For a
//! listed spelling the listed word comes first, also when the dictionary does not have it. A pick, a
//! correction or a rejection, the person's own or in the base, wins over it.
//!
//! File format: UTF-8, tab-separated, lines starting with `#` are notes. The first other line is the
//! header `latin | arabic | kind | dialects` (tab-separated); then one row per spelling:
//!
//! - `latin`: the spelling as typed, one word (letters, the digits used for Arabic sounds, `'`).
//! - `arabic`: the word in Arabic script (letters and harakat). A name or a set phrase of up to three
//!   words, such as عبد الله or ما شاء الله, may have single spaces between them.
//! - `kind`: `word` or `name`.
//! - `dialects`: where the row applies: `MAG` (Darija), `MSA`, `EGY`, `LEV`, `GLF`, `IRQ`, several
//!   separated by commas, or `all`.
//!
//! Two rows for the same spelling may not give different words for the same dialect.
//!
//! The words are matched on the whole typed spelling only: a listed word is not found behind a prefix
//! typed in the same word (`w`, `b`, `l`, `f`, the article).

use std::collections::{BTreeMap, HashSet};
use t3a_engine::dialect::{Dialect, ALL};
use t3a_engine::normalize::LatinBuffer;
use t3a_engine::user::MemoryUser;

pub const HEADER: [&str; 4] = ["latin", "arabic", "kind", "dialects"];
/// Maximum size read for a default word list file.
pub const MAX_WORDS_BYTES: u64 = 4 * 1024 * 1024;
/// The journal's limits: a person may pick a listed word later, and that pick must fit a record.
const MAX_KEY_BYTES: usize = 32;
const MAX_WORD_BYTES: usize = 84;
const ALL_DIALECTS: u8 = 0b11_1111;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Name,
}

#[derive(Clone, Debug)]
pub struct Row {
    /// As written in the file.
    pub latin: String,
    /// The engine's key for it (what typing that spelling looks up).
    pub key: String,
    pub arabic: String,
    pub kind: Kind,
    /// Bit `Dialect::bit()` per dialect the row applies to.
    pub dialects: u8,
    /// Line number in the file (1-based).
    pub line: usize,
}

/// A checked word list.
#[derive(Clone, Debug, Default)]
pub struct Words {
    pub rows: Vec<Row>,
    /// Rows that repeat an earlier row exactly (same spelling, word and dialects); kept once.
    pub repeated: usize,
}

/// One problem in a word list, for the person editing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub what: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.what)
    }
}

/// Arabic letters and harakat only (U+0621–U+064A letters, U+064B–U+0652 and U+0670 marks, the
/// extended letters U+0671–U+06D3 and the Arabic Supplement letters U+0750–U+077F, such as the
/// Moroccan ݣ), up to three words separated by single spaces.
pub fn is_arabic_text(s: &str) -> bool {
    let parts: Vec<&str> = s.split(' ').collect();
    parts.len() <= 3
        && parts.iter().all(|p| {
            let letters = p.chars().filter(|c| is_letter(*c)).count();
            letters > 0 && p.chars().all(|c| is_letter(c) || is_mark(c))
        })
}

pub fn is_letter(c: char) -> bool {
    ('\u{0621}'..='\u{063A}').contains(&c)
        || ('\u{0641}'..='\u{064A}').contains(&c)
        || ('\u{0671}'..='\u{06D3}').contains(&c)
        || ('\u{0750}'..='\u{077F}').contains(&c)
}

fn is_mark(c: char) -> bool {
    t3a_engine::arabic::is_mark(c)
}

/// The engine's key for a typed spelling, or `None` if the spelling is not one typed word.
pub fn key_of(latin: &str) -> Option<String> {
    let mut buf = LatinBuffer::new();
    buf.set(latin);
    let whole = buf.raw() == latin;
    let has_letter = latin.chars().any(|c| c.is_ascii_alphabetic());
    let key = buf.key();
    (whole && has_letter && !key.is_empty() && key.len() <= MAX_KEY_BYTES).then_some(key)
}

fn parse_dialects(s: &str) -> Option<u8> {
    if s.eq_ignore_ascii_case("all") {
        return Some(ALL_DIALECTS);
    }
    let mut m = 0u8;
    for part in s.split(',') {
        m |= Dialect::parse(part.trim())?.bit();
    }
    (m != 0).then_some(m)
}

fn dialect_names(mask: u8) -> String {
    if mask == ALL_DIALECTS {
        return "all".into();
    }
    ALL.iter().filter(|d| mask & d.bit() != 0).map(|d| d.code()).collect::<Vec<_>>().join(",")
}

impl Words {
    /// Read a list. Returns the rows that are valid and every problem found (an empty list of
    /// problems means the file is correct). Rows that disagree with each other are all left out.
    pub fn parse(text: &str) -> (Words, Vec<Problem>) {
        let mut problems = Vec::new();
        let mut rows: Vec<Row> = Vec::new();
        let mut seen: HashSet<(String, String, u8)> = HashSet::new();
        let mut repeated = 0;
        let mut header_seen = false;
        for (i, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = i + 1;
            let l = raw.trim_end_matches('\r');
            if l.trim().is_empty() || l.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = l.split('\t').collect();
            if !header_seen {
                header_seen = true;
                if f.iter().map(|c| c.trim()).eq(HEADER.iter().copied()) {
                    continue;
                }
                problems.push(Problem { line, what: format!("the first line must be the header: {}", HEADER.join(" TAB ")) });
            }
            if f.len() != 4 {
                problems.push(Problem { line, what: format!("{} columns, 4 expected (latin, arabic, kind, dialects)", f.len()) });
                continue;
            }
            let (latin, arabic) = (f[0].trim(), f[1].trim());
            let mut bad = Vec::new();
            let key = key_of(latin);
            if key.is_none() {
                bad.push(format!("“{latin}” is not one typed word (letters, digits, ')"));
            }
            if !is_arabic_text(arabic) {
                bad.push(format!("“{arabic}” is not Arabic script only (letters and harakat, up to three words)"));
            } else if arabic.len() > MAX_WORD_BYTES {
                bad.push("the Arabic is too long".into());
            }
            let kind = match f[2].trim() {
                "word" => Some(Kind::Word),
                "name" => Some(Kind::Name),
                other => {
                    bad.push(format!("kind “{other}”: word or name expected"));
                    None
                }
            };
            let dialects = parse_dialects(f[3].trim());
            if dialects.is_none() {
                bad.push(format!("dialects “{}”: all, or codes among MAG MSA EGY LEV GLF IRQ", f[3].trim()));
            }
            if !bad.is_empty() {
                problems.extend(bad.into_iter().map(|what| Problem { line, what }));
                continue;
            }
            let row = Row {
                latin: latin.to_string(),
                key: key.unwrap_or_default(),
                arabic: arabic.to_string(),
                kind: kind.unwrap_or(Kind::Word),
                dialects: dialects.unwrap_or(0),
                line,
            };
            if !seen.insert((row.key.clone(), row.arabic.clone(), row.dialects)) {
                repeated += 1;
                continue;
            }
            rows.push(row);
        }
        // Rows for the same spelling that give different words for a common dialect disagree (O(N)).
        let mut by_key: BTreeMap<&str, [Option<usize>; 6]> = BTreeMap::new();
        let mut drop = vec![false; rows.len()];
        let mut conflicts: HashSet<(usize, usize)> = HashSet::new();
        for (i, r) in rows.iter().enumerate() {
            let slots = by_key.entry(r.key.as_str()).or_default();
            for d in ALL {
                if r.dialects & d.bit() == 0 {
                    continue;
                }
                match slots[d as usize] {
                    None => slots[d as usize] = Some(i),
                    Some(prev) if rows[prev].arabic != r.arabic => {
                        drop[prev] = true;
                        drop[i] = true;
                        if conflicts.insert((prev, i)) {
                            let common = rows[prev].dialects & r.dialects;
                            problems.push(Problem {
                                line: r.line,
                                what: format!(
                                    "“{}” gives {} here and {} on line {} for {}",
                                    r.latin,
                                    r.arabic,
                                    rows[prev].arabic,
                                    rows[prev].line,
                                    dialect_names(common)
                                ),
                            });
                        }
                    }
                    Some(_) => {}
                }
            }
        }
        let rows = rows.into_iter().zip(drop).filter(|(_, d)| !d).map(|(r, _)| r).collect();
        problems.sort_by_key(|p| p.line);
        (Words { rows, repeated }, problems)
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// (words, names).
    pub fn counts(&self) -> (usize, usize) {
        let names = self.rows.iter().filter(|r| r.kind == Kind::Name).count();
        (self.rows.len() - names, names)
    }

    /// The rows that apply to dialect `d`, as a user model whose choices put each listed word first.
    pub fn for_dialect(&self, d: Dialect) -> MemoryUser {
        let mut u = MemoryUser::new();
        for r in self.rows.iter().filter(|r| r.dialects & d.bit() != 0) {
            u.record(&r.key, &r.arabic, 0, false, None);
        }
        u
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use t3a_engine::UserScorer;

    const SAMPLE: &str = "# sample\nlatin\tarabic\tkind\tdialects\n\
        9dim\tقديم\tword\tMAG\n\
        Sara\tسارة\tname\tall\n\
        abdellah\tعبد الله\tname\tall\n\
        ezzayak\tازيك\tword\tEGY\n\
        9dim\tقديم\tword\tMAG\n";

    #[test]
    fn a_sample_list_reads_with_keys_and_dialects() {
        let (w, problems) = Words::parse(SAMPLE);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(w.rows.len(), 4);
        assert_eq!(w.repeated, 1);
        assert_eq!(w.counts(), (2, 2));
        assert_eq!(w.rows[1].key, "sara", "keys are the engine's normalised spelling");
        let mag = w.for_dialect(Dialect::Mag);
        assert_eq!(mag.sticky("9dim").as_deref(), Some("قديم"));
        assert_eq!(mag.sticky("abdellah").as_deref(), Some("عبد الله"));
        assert_eq!(mag.sticky("ezzayak"), None);
        let msa = w.for_dialect(Dialect::Msa);
        assert_eq!(msa.sticky("9dim"), None);
        assert_eq!(msa.sticky("sara").as_deref(), Some("سارة"));
    }

    #[test]
    fn mistakes_are_reported_with_their_line() {
        let text = "latin\tarabic\tkind\tdialects\n\
            9dim\tqdim\tword\tMAG\n\
            two words\tكلمة\tword\tMAG\n\
            bard\tبارد\tadjective\tMAG\n\
            bard\tبارد\tword\tMARS\n\
            lila\tليلة\tword\tMAG,MSA\n\
            lila\tليلا\tword\tMSA\n\
            lila\tليلى\tname\tEGY\n\
            only three\tcolumns\there\n";
        let (w, problems) = Words::parse(text);
        let lines: Vec<usize> = problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, vec![2, 3, 4, 5, 7, 9], "{problems:#?}");
        assert!(problems[4].what.contains("MSA"), "{}", problems[4]);
        // The two lila rows that disagree are left out; the Egyptian one stays.
        assert_eq!(w.rows.len(), 1);
        assert_eq!(w.rows[0].arabic, "ليلى");
        // A missing header is a problem too.
        let (_, p) = Words::parse("9dim\tقديم\tword\tMAG\n");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].line, 1);
        // A header alone is a valid, empty list.
        let (w, p) = Words::parse("# notes\nlatin\tarabic\tkind\tdialects\n");
        assert!(w.is_empty() && p.is_empty());
    }

    #[test]
    fn phrases_of_up_to_three_words_and_moroccan_letters_are_arabic() {
        assert!(is_arabic_text("ما شاء الله"));
        assert!(is_arabic_text("عبد الله"));
        assert!(is_arabic_text("نݣليزية"));
        assert!(is_arabic_text("ڭال"));
        assert!(!is_arabic_text("لا حول ولا قوة"), "four words");
        assert!(!is_arabic_text("ما  شاء"), "two spaces in a row");
        assert!(!is_arabic_text("ما شاء "), "a trailing space");
        assert!(!is_arabic_text("salam"));
    }
}
