//! Measure Kanmli's ranking on a test list, with the same engine and dialects as the input method.
//!
//!   kanmli-eval <list.tsv>... [--model ../models/type3arabi.dat] [--dialect darija|standard|egyptian|
//!           levantine|gulf|iraqi|auto] [--k 3] [--misses] [--first] [--rows EGY] [--words data/default-words.tsv]
//!           [--pi MSA=0.6,MAG=0.4] [--params "distinct_bonus = 0.3;distinct_cap = 3"]
//!
//! A list is TSV: `latin<TAB>expected|alternative|…[<TAB>dialect…]`; lines starting with `#` and a
//! header line (`latin` or `arabizi` first) are skipped. `--rows CODE` keeps the rows whose third column
//! names that dialect (upstream's `data/eval` lists). A row counts as right when a candidate equals one
//! of the expected spellings, ignoring diacritics (as upstream `t3a-cli eval` does). Nothing is learned;
//! `--words` uses the default word list. `--first` prints `latin<TAB>first choice` for each row
//! for comparison with the reviewed files in `eval/baseline/`.
use kanmli_core::{
    Kanmli, KANMLI_AUTO, KANMLI_DARIJA, KANMLI_EGYPTIAN, KANMLI_GULF, KANMLI_IRAQI, KANMLI_LEVANTINE,
    KANMLI_STANDARD,
};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let val = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let files: Vec<&String> = {
        let mut skip = false;
        args.iter()
            .filter(|a| {
                if skip { skip = false; return false; }
                if a.starts_with("--") { skip = !matches!(a.as_str(), "--misses" | "--first"); return false; }
                true
            })
            .collect()
    };
    if files.is_empty() {
        eprintln!("usage: kanmli-eval <list.tsv>... [--dialect darija|standard|egyptian|levantine|gulf|iraqi|auto] [--k 3] [--misses] [--first] [--rows CODE] [--words FILE] [--model path]");
        std::process::exit(2);
    }
    let model = val("--model").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../models/type3arabi.dat")
    });
    let k: usize = val("--k").and_then(|v| v.parse().ok()).unwrap_or(3);
    let dialect = val("--dialect").or_else(|| val("--profile")).unwrap_or_else(|| "darija".into());
    let rows = val("--rows");
    let params = val("--params").map(|p| p.replace(';', "\n"));
    let Some(mut kn) = Kanmli::open_for_eval(&model, params.as_deref()) else {
        eprintln!("cannot load {}", model.display());
        std::process::exit(1);
    };
    if let Some(w) = val("--words") {
        let text = std::fs::read_to_string(&w).unwrap_or_else(|e| panic!("{w}: {e}"));
        kn.set_words_pub(&text);
    }
    kn.set_dialect_pub(match dialect.as_str() {
        "darija" => KANMLI_DARIJA,
        "standard" | "formal" => KANMLI_STANDARD,
        "egyptian" => KANMLI_EGYPTIAN,
        "levantine" => KANMLI_LEVANTINE,
        "gulf" => KANMLI_GULF,
        "iraqi" => KANMLI_IRAQI,
        "auto" => KANMLI_AUTO,
        other => {
            eprintln!("unknown dialect {other}");
            std::process::exit(2);
        }
    });
    if let Some(spec) = val("--pi") {
        let mut pi = [0f32; 6];
        for part in spec.split(',') {
            let (d, w) = part.split_once('=').expect("--pi MSA=0.6,MAG=0.4");
            let i = ["MSA", "LEV", "EGY", "GLF", "IRQ", "MAG"].iter().position(|x| x.eq_ignore_ascii_case(d)).expect("dialect");
            pi[i] = w.parse().expect("weight");
        }
        let s: f32 = pi.iter().sum();
        pi.iter_mut().for_each(|x| *x /= s);
        kn.set_posterior(pi);
    }
    let strip = |s: &str| -> String { s.chars().filter(|c| !('\u{064B}'..='\u{0652}').contains(c) && *c != '\u{0670}').collect() };
    let (mut n, mut top1, mut hitk, mut mrr) = (0u32, 0u32, 0u32, 0f64);
    let mut misses = Vec::new();
    let first_only = args.iter().any(|a| a == "--first");
    for f in files {
        let text = std::fs::read_to_string(f).unwrap_or_else(|e| panic!("{f}: {e}"));
        for line in text.lines() {
            if line.trim().is_empty() || line.starts_with('#') || line.starts_with("latin\t") || line.starts_with("arabizi\t") {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 2 {
                continue;
            }
            if let Some(code) = &rows {
                let d = cols.get(2).copied().unwrap_or("");
                if !d.split(',').any(|x| x.trim().eq_ignore_ascii_case(code)) {
                    continue;
                }
            }
            let expected: Vec<String> = cols[1].split('|').map(|e| strip(e.trim())).collect();
            let listed = kn.candidates_for(cols[0].trim());
            if first_only {
                println!("{}\t{}", cols[0].trim(), listed.first().map(String::as_str).unwrap_or(""));
                continue;
            }
            let got: Vec<String> = listed.iter().map(|c| strip(c)).collect();
            let rank = got.iter().position(|g| expected.contains(g));
            n += 1;
            if rank == Some(0) { top1 += 1; }
            if rank.is_some_and(|r| r < k) { hitk += 1; }
            if let Some(r) = rank { mrr += 1.0 / (r as f64 + 1.0); }
            if rank != Some(0) {
                misses.push(format!("  {}\t{}\tgot: {}", cols[0], cols[1], got.iter().take(3).cloned().collect::<Vec<_>>().join(" · ")));
            }
        }
    }
    if first_only {
        return;
    }
    let pct = |x: u32| 100.0 * x as f64 / n.max(1) as f64;
    println!("| dialect | n | first choice | in first {k} | MRR |\n|---|---|---|---|---|");
    println!("| {dialect} | {n} | {:.1}% ({top1}) | {:.1}% ({hitk}) | {:.3} |", pct(top1), pct(hitk), mrr / n.max(1) as f64);
    if args.iter().any(|a| a == "--misses") && !misses.is_empty() {
        println!("\nmisses (latin, expected, got top 3):\n{}", misses.join("\n"));
    }
}
