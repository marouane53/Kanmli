//! The personal score: per day, how many words were typed and how many of them the first suggestion
//! got right. Numbers only, never words: `score.tsv` in the user folder, one line per day.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub const COMMITTED: usize = 0;
/// The first suggestion was kept (a plain Space that was not corrected, or an explicit pick of it).
pub const KEPT: usize = 1;
/// Another suggestion was picked from the list.
pub const PICKED: usize = 2;
/// The word was corrected afterwards.
pub const CORRECTED: usize = 3;

const FILE: &str = "score.tsv";
/// Days kept in the file.
const KEEP_DAYS: i64 = 400;
/// Write the file after this many new counts (it is also written on flush and close).
const SAVE_EVERY: u32 = 50;

pub type Counts = [u32; 4];

#[derive(Default)]
pub struct Score {
    path: Option<PathBuf>,
    /// Seconds east of UTC, for the local date.
    offset: i64,
    /// Cached contents of `score.tsv`, loaded lazily on first read/save.
    saved: Option<BTreeMap<i64, Counts>>,
    /// Signed count deltas not written yet, by day number (days since 1970-01-01, local).
    pending: BTreeMap<i64, [i32; 4]>,
    unsaved: u32,
}

/// Days since 1970-01-01 for a civil date (proleptic Gregorian).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day number.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn parse_day(s: &str) -> Option<i64> {
    let mut it = s.split('-');
    let y: i64 = it.next()?.parse().ok().filter(|y| (1970..=9999).contains(y))?;
    let m: u32 = it.next()?.parse().ok().filter(|m| (1..=12).contains(m))?;
    let d: u32 = it.next()?.parse().ok().filter(|d| (1..=31).contains(d))?;
    if it.next().is_some() {
        return None;
    }
    let days = days_from_civil(y, m, d);
    (civil_from_days(days) == (y, m, d)).then_some(days)
}

fn day_text(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Score {
    pub fn new(dir: Option<&Path>) -> Self {
        Score {
            path: dir.map(|d| d.join(FILE)),
            ..Default::default()
        }
    }

    pub fn set_offset(&mut self, seconds_east: i64) {
        self.offset = seconds_east.clamp(-14 * 3600, 14 * 3600);
    }

    pub fn offset(&self) -> i64 {
        self.offset
    }

    pub fn today(&self) -> i64 {
        (now_unix() + self.offset).div_euclid(86_400)
    }

    pub fn add(&mut self, what: usize) {
        self.add_on(self.today(), what);
    }

    pub fn add_on(&mut self, day: i64, what: usize) {
        if what < 4 {
            let e = self.pending.entry(day).or_default();
            e[what] = e[what].saturating_add(1);
            self.unsaved = self.unsaved.saturating_add(1);
            if self.unsaved >= SAVE_EVERY {
                let _ = self.save();
            }
        }
    }

    /// Record a negative delta for today so decrements persist across `save()` and clamp per day.
    pub fn undo(&mut self, what: usize) {
        if what >= 4 {
            return;
        }
        let day = self.today();
        let e = self.pending.entry(day).or_default();
        e[what] = e[what].saturating_sub(1);
        self.unsaved = self.unsaved.saturating_add(1);
        if self.unsaved >= SAVE_EVERY {
            let _ = self.save();
        }
    }

    fn read_from_disk(path: &Path) -> BTreeMap<i64, Counts> {
        let mut m = BTreeMap::new();
        let Some(text) = std::fs::read_to_string(path).ok() else {
            return m;
        };
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() != 5 {
                continue;
            }
            let Some(day) = parse_day(f[0]) else { continue };
            let mut c = [0u32; 4];
            for (i, v) in f[1..].iter().enumerate() {
                c[i] = v.trim().parse().unwrap_or(0);
            }
            m.insert(day, c);
        }
        m
    }

    fn saved_map(&self) -> BTreeMap<i64, Counts> {
        if let Some(ref s) = self.saved {
            return s.clone();
        }
        self.path.as_deref().map(Self::read_from_disk).unwrap_or_default()
    }

    /// Add the pending counts to the file (only clears `pending` once the rename succeeds).
    pub fn save(&mut self) -> std::io::Result<()> {
        let Some(path) = self.path.clone() else {
            self.pending.clear();
            self.unsaved = 0;
            return Ok(());
        };
        if self.pending.is_empty() || self.pending.values().all(|c| *c == [0; 4]) {
            self.pending.clear();
            self.unsaved = 0;
            return Ok(());
        }
        let mut all = Self::read_from_disk(&path);
        for (&day, &c) in &self.pending {
            let e = all.entry(day).or_default();
            for i in 0..4 {
                e[i] = e[i].saturating_add_signed(c[i]);
            }
        }
        let oldest = self.today() - KEEP_DAYS;
        let mut out = String::from(
            "# Kanmli: words typed per day, numbers only.\n\
             # day\twords\tfirst suggestion kept\tanother suggestion picked\tcorrected afterwards\n",
        );
        for (day, c) in all.range(oldest..) {
            out.push_str(&format!("{}\t{}\t{}\t{}\t{}\n", day_text(*day), c[0], c[1], c[2], c[3]));
        }
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("tsv.{}.{seq}.tmp", std::process::id()));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let res = (|| -> std::io::Result<()> {
            let mut f = opts.open(&tmp)?;
            f.write_all(out.as_bytes())?;
            f.sync_all()?;
            Ok(())
        })();
        if let Err(e) = res {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        self.pending.clear();
        self.unsaved = 0;
        self.saved = Some(all);
        Ok(())
    }

    /// Totals over the last `days` days (today included), saved (cached) and pending.
    pub fn totals(&mut self, days: i64) -> Counts {
        if self.saved.is_none() {
            self.saved = Some(self.saved_map());
        }
        let from = self.today() - days.max(1) + 1;
        let mut t = [0u32; 4];
        let Some(saved) = self.saved.as_ref() else {
            return [0; 4];
        };
        let mut merged: BTreeMap<i64, Counts> = saved.range(from..).map(|(&d, &c)| (d, c)).collect();
        for (&d, &delta) in self.pending.range(from..) {
            let e = merged.entry(d).or_default();
            for i in 0..4 {
                e[i] = e[i].saturating_add_signed(delta[i]);
            }
        }
        for c in merged.values() {
            for i in 0..4 {
                t[i] = t[i].saturating_add(c[i]);
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 11)), (2026, 12, 11));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(day_text(days_from_civil(2000, 3, 1)), "2000-03-01");
        assert_eq!(parse_day("2026-12-11"), Some(days_from_civil(2026, 12, 11)));
        assert_eq!(parse_day("2026-13-01"), None);
        assert_eq!(parse_day("2026-02-31"), None);
        assert_eq!(parse_day("9999999999999999999-01-01"), None);
        assert_eq!(parse_day("2026-12-11-extra"), None);
    }

    #[test]
    fn counts_add_up_across_saves_and_windows() {
        let dir = std::env::temp_dir().join(format!("kanmli-score-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Score::new(Some(&dir));
        let today = s.today();
        for _ in 0..3 {
            s.add_on(today, COMMITTED);
        }
        s.add_on(today, KEPT);
        s.add_on(today - 10, COMMITTED);
        s.save().unwrap();
        s.add_on(today, KEPT);
        assert_eq!(s.totals(7), [3, 2, 0, 0]);
        assert_eq!(s.totals(30), [4, 2, 0, 0]);
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.lines().filter(|l| !l.starts_with('#')).all(|l| l.split('\t').count() == 5));
        let mut s2 = Score::new(Some(&dir));
        assert_eq!(s2.totals(7), [3, 1, 0, 0]); // the pending count was not saved yet
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undo_persists_after_save_and_clamps_per_day() {
        let dir = std::env::temp_dir().join(format!("kanmli-score-undo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Score::new(Some(&dir));
        let today = s.today();
        s.add_on(today - 1, KEPT);
        s.add_on(today, COMMITTED);
        s.add_on(today, KEPT);
        s.save().unwrap();

        // Undo after save must survive the next save() and reload from disk.
        s.undo(KEPT);
        assert_eq!(s.totals(7), [1, 1, 0, 0]);
        s.save().unwrap();
        let mut s2 = Score::new(Some(&dir));
        assert_eq!(s2.totals(7), [1, 1, 0, 0]);

        // Extra undo on today clamps today at 0 without borrowing from yesterday.
        s.undo(KEPT);
        s.undo(KEPT);
        assert_eq!(s.totals(7), [1, 1, 0, 0]);
        s.save().unwrap();
        let mut s3 = Score::new(Some(&dir));
        assert_eq!(s3.totals(7), [1, 1, 0, 0]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
