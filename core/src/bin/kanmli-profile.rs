//! `kanmli-profile`: check, normalize and list Kanmli writing profiles, check the default word list,
//! and check a copy of a user folder. Used by scripts/build.sh, scripts/package.sh and scripts/test.sh.
//! Prints counts, never learned words (except `listing`, which writes the listing file the person
//! reads before sharing).
//!
//! ```text
//! kanmli-profile check FILE
//! kanmli-profile normalize IN OUT
//! kanmli-profile listing IN OUT --model M [--shared]
//! kanmli-profile check-words data/default-words.tsv [--against LIST.tsv ...]
//! kanmli-profile journal-check COPY_OF_USER_FOLDER --model M
//! ```

use kanmli_core::profile::{is_unsafe_display_char, Profile, MAX_PROFILE_BYTES};
use kanmli_core::{Kanmli, KANMLI_DARIJA, KANMLI_STANDARD};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::exit;
use std::sync::atomic::{AtomicU64, Ordering};
use t3a_engine::journal::RECORD_SIZE;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn fail(msg: &str) -> ! {
    eprintln!("kanmli-profile: {msg}");
    exit(1)
}

fn sanitize_terminal(s: &str) -> String {
    s.chars().filter(|&c| !is_unsafe_display_char(c)).collect()
}

fn read_limited(path: &str, max_bytes: u64) -> String {
    let f = File::open(path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        fail(&format!("{path}: not a regular file"));
    }
    let mut buf = Vec::new();
    f.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    if buf.len() as u64 > max_bytes {
        fail(&format!("{path}: file is too large"));
    }
    String::from_utf8(buf).unwrap_or_else(|e| fail(&format!("{path}: {e}")))
}

fn write_atomic_private(path: &Path, text: &str) {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("out");
    let tmp = path.with_file_name(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let res = (|| -> std::io::Result<()> {
        let mut f = opts.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        fail(&format!("{}: {e}", path.display()));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        fail(&format!("{}: {e}", path.display()));
    }
}

struct TempDir(PathBuf);
impl TempDir {
    fn create(prefix: &str) -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{seq}", std::process::id()));
        let mut created = dir.clone();
        let mut n = 0u32;
        loop {
            match std::fs::create_dir(&created) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => {
                    n += 1;
                    created = std::env::temp_dir().join(format!("{prefix}-{}-{seq}-{n}", std::process::id()));
                }
                Err(e) => fail(&format!("cannot create temporary directory: {e}")),
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&created, std::fs::Permissions::from_mode(0o700));
        }
        TempDir(created)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read(path: &str) -> (Profile, usize) {
    let text = read_limited(path, MAX_PROFILE_BYTES);
    Profile::parse(&text).unwrap_or_else(|e| fail(&format!("{path}: {e}")))
}

fn model_arg(args: &[String]) -> PathBuf {
    args.windows(2)
        .find(|w| w[0] == "--model")
        .map(|w| PathBuf::from(&w[1]))
        .unwrap_or_else(|| fail("--model PATH is required"))
}

fn summary(p: &Profile, skipped: usize) -> String {
    let c = p.counts();
    format!(
        "{} entries: {} chosen, {} often, {} rejected, {} kept in Latin{}",
        c.entries,
        c.chosen,
        c.often,
        c.rejected,
        c.latin,
        if skipped > 0 { format!("; {skipped} lines skipped (not valid entries)") } else { String::new() }
    )
}

fn journal_check(dir: &Path, model: &Path) {
    let journal = dir.join("journal.t3j");
    let snapshot = dir.join("snapshot.t3u");
    let j0 = std::fs::read(&journal).unwrap_or_default();
    let s0 = std::fs::read(&snapshot).ok();
    let scratch = TempDir::create("kanmli-profile-check");
    let file = scratch.0.join("check.kanmli");

    let mut kn = Kanmli::open_with_user(model, dir, None).unwrap_or_else(|| fail("cannot open the model"));
    let (choices, negs, weak) = kn.learned_counts();
    let keys = kn.learned_keys();
    let mut before = Vec::new();
    for p in [KANMLI_DARIJA, KANMLI_STANDARD] {
        kn.set_dialect_pub(p);
        before.extend(keys.iter().map(|k| kn.top(k)));
    }
    let mut stock_kn = Kanmli::open_for_eval(model, None).unwrap_or_else(|| fail("cannot open the model"));
    let mut stock = Vec::new();
    for p in [KANMLI_DARIJA, KANMLI_STANDARD] {
        stock_kn.set_dialect_pub(p);
        stock.extend(keys.iter().map(|k| stock_kn.candidates_for(k).first().cloned()));
    }
    let profile = kn.save_profile_pub(&file, None, "check").unwrap_or_else(|e| fail(&e.to_string()));
    drop(kn);
    let j1 = std::fs::read(&journal).unwrap_or_default();
    let s1 = std::fs::read(&snapshot).ok();

    let fresh = scratch.0.join("fresh/user");
    let mut f = Kanmli::open_with_user(model, &fresh, None).unwrap_or_else(|| fail("cannot open the model"));
    f.load_profile_pub(&file, true).unwrap_or_else(|e| fail(&e.to_string()));
    let mut after = Vec::new();
    for p in [KANMLI_DARIJA, KANMLI_STANDARD] {
        f.set_dialect_pub(p);
        after.extend(keys.iter().map(|k| f.top(k)));
    }
    drop(f);
    drop(scratch);

    let n = before.len();
    // Why a first choice differs, as evidence counts only (no words).
    let why: Vec<String> = (0..n)
        .filter(|&i| before[i] != after[i])
        .map(|i| {
            let k = &keys[i % keys.len()];
            let (c, ng, w) = evidence(model, dir, k);
            format!(
                "{} profile: {c} choices, {ng} rejections, {w} weak votes; in the profile: {}",
                if i < keys.len() { "Darija" } else { "Standard Arabic" },
                profile.keys.contains_key(k)
            )
        })
        .collect();
    let changed: Vec<usize> = (0..n).filter(|&i| before[i] != stock[i]).collect();
    let same = (0..n).filter(|&i| before[i] == after[i]).count();
    let reproduced = changed.iter().filter(|&&i| before[i] == after[i]).count();
    println!(
        "journal: {} records ({} bytes){}",
        j0.len() / RECORD_SIZE,
        j0.len(),
        if j0 == j1 && s0 == s1 { ", unchanged after open and close" } else { ", CHANGED" }
    );
    println!("learned: {choices} choices, {negs} rejections, {weak} weak votes, on {} spellings", keys.len());
    println!("profile: {}", summary(&profile, 0));
    println!(
        "first choice (Darija and Standard Arabic, {n} checks): the profile alone gives the same as the full learning in {same}; \
         of the {} where learning changes the stock first choice, it reproduces {reproduced}",
        changed.len()
    );
    for w in why {
        println!("  differs: {w}");
    }
    if j0 != j1 || s0 != s1 {
        exit(2);
    }
}

/// (choices, rejections, weak votes) for one spelling, read from the user folder.
fn evidence(model: &Path, dir: &Path, key: &str) -> (usize, u32, u32) {
    let _ = model;
    let store = t3a_engine::UserStore::open_with(dir, true, true).unwrap();
    store
        .with_model(|u| {
            let c = u.choices_by_key().into_iter().find(|(k, _)| k == key).map_or(0, |(_, l)| l.len());
            let n = u.negatives().iter().filter(|(k, _, _)| k == key).map(|x| x.2).sum();
            let w = u.weak_votes().iter().filter(|(k, _, _)| k == key).map(|x| x.2).sum();
            (c, n, w)
        })
        .unwrap_or_default()
}

/// Check the default word list: problems with their line (exit 1 if any), counts, and how many rows of
/// each `--against` list have a listed spelling (those rows measure the list, not the engine).
fn check_words(path: &str, against: &[String]) {
    use kanmli_core::words::{key_of, Words, MAX_WORDS_BYTES};
    let text = read_limited(path, MAX_WORDS_BYTES);
    let (w, problems) = Words::parse(&text);
    let (words, names) = w.counts();
    println!(
        "{path}: {} rows: {words} words, {names} names{}",
        w.rows.len(),
        if w.repeated > 0 { format!(" ({} repeated rows kept once)", w.repeated) } else { String::new() }
    );
    let keys: std::collections::HashSet<&str> = w.rows.iter().map(|r| r.key.as_str()).collect();
    for list in against {
        let t = read_limited(list, MAX_WORDS_BYTES);
        let latin: Vec<&str> = t
            .trim_start_matches('\u{feff}')
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .filter_map(|l| l.split('\t').next().map(str::trim))
            .filter(|c| !c.eq_ignore_ascii_case("latin") && !c.eq_ignore_ascii_case("arabizi"))
            .collect();
        let hits = latin.iter().filter(|c| key_of(c).is_some_and(|k| keys.contains(k.as_str()))).count();
        println!("  {hits} of {} rows of {list} have a listed spelling", latin.len());
    }
    for p in &problems {
        eprintln!("{path}: line {}: {}", p.line, sanitize_terminal(&p.what));
    }
    if !problems.is_empty() {
        fail(&format!("{} problems in {path}", problems.len()));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") if args.len() >= 2 => {
            let (p, skipped) = read(&args[1]);
            println!("{}", summary(&p, skipped));
            if p.is_empty() {
                fail("the profile has no entries");
            }
        }
        Some("normalize") if args.len() >= 3 => {
            let (p, _) = read(&args[1]);
            write_atomic_private(Path::new(&args[2]), &p.write());
        }
        Some("listing") if args.len() >= 3 => {
            let (p, _) = read(&args[1]);
            let kn = Kanmli::open_for_eval(&model_arg(&args), None).unwrap_or_else(|| fail("cannot open the model"));
            let name = Path::new(&args[1]).file_name().and_then(|n| n.to_str()).unwrap_or("the profile");
            let note = if args.iter().any(|a| a == "--shared") {
                Profile::NOTE_FOR_RECIPIENT.to_string()
            } else {
                Profile::note_for_owner(name)
            };
            write_atomic_private(Path::new(&args[2]), &p.listing(&note, &|w| kn.is_in_dictionary(w)));
        }
        Some("check-words") if args.len() >= 2 => {
            if args[1].starts_with("--") {
                fail("usage: kanmli-profile check-words FILE [--against LIST...]");
            }
            let against: Vec<String> = args.iter().skip_while(|a| *a != "--against").skip(1).cloned().collect();
            check_words(&args[1], &against)
        }
        Some("journal-check") if args.len() >= 2 => journal_check(Path::new(&args[1]), &model_arg(&args)),
        _ => fail(
            "usage: kanmli-profile check FILE | normalize IN OUT | listing IN OUT --model M [--shared] | \
             check-words FILE [--against LIST...] | journal-check DIR --model M",
        ),
    }
}
