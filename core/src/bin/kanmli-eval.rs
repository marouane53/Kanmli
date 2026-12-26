//! Measure Kanmli's ranking on a test list, with the same engine and dialects as the input method.
//!
//!   kanmli-eval <list.tsv>... [--model ../models/type3arabi.dat] [--dialect darija|standard|egyptian|
//!           levantine|gulf|iraqi|auto] [--k 3] [--misses] [--rows EGY] [--words data/default-words.tsv]
//!           [--pi MSA=0.6,MAG=0.4] [--params "distinct_bonus = 0.3;distinct_cap = 3"]
//!
//! A list is TSV: `latin<TAB>expected|alternative|…[<TAB>dialect…]`; lines starting with `#` and a
//! header line (`latin` or `arabizi` first) are skipped. `--rows CODE` keeps the rows whose third column
//! names that dialect (upstream's `data/eval` lists). A row counts as right when a candidate equals one
//! of the expected spellings, ignoring diacritics (as upstream `t3a-cli eval` does). Nothing is learned;
//! `--words` ranks with a default word list as the app does.
use kanmli_core::{
    Kanmli, KANMLI_AUTO, KANMLI_DARIJA, KANMLI_EGYPTIAN, KANMLI_GULF, KANMLI_IRAQI, KANMLI_LEVANTINE,
    KANMLI_STANDARD,
};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut files: Vec<&str> = Vec::new();
    let mut model_arg: Option<String> = None;
    let mut dialect_arg: Option<String> = None;
    let mut k_arg: Option<String> = None;
    let mut rows: Option<String> = None;
    let mut words_arg: Option<String> = None;
    let mut pi_arg: Option<String> = None;
    let mut params_arg: Option<String> = None;
    let mut show_misses = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--misses" => show_misses = true,
            "--model" | "--dialect" | "--profile" | "--k" | "--rows" | "--words" | "--pi" | "--params" => {
                let flag = args[i].as_str();
                let Some(val) = args.get(i + 1) else {
                    eprintln!("missing value for {flag}");
                    std::process::exit(2);
                };
                match flag {
                    "--model" => model_arg = Some(val.clone()),
                    "--dialect" | "--profile" => dialect_arg = Some(val.clone()),
                    "--k" => k_arg = Some(val.clone()),
                    "--rows" => rows = Some(val.clone()),
                    "--words" => words_arg = Some(val.clone()),
                    "--pi" => pi_arg = Some(val.clone()),
                    "--params" => params_arg = Some(val.clone()),
                    _ => {}
                }
                i += 1;
            }
            other if other.starts_with("--") => {
                eprintln!("unknown option {other}");
                std::process::exit(2);
            }
            file => files.push(file),
        }
        i += 1;
    }
    if files.is_empty() {
        eprintln!("usage: kanmli-eval <list.tsv>... [--dialect darija|standard|egyptian|levantine|gulf|iraqi|auto] [--k 3] [--misses] [--rows CODE] [--words FILE] [--model path]");
        std::process::exit(2);
    }
    let model = model_arg.map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../models/type3arabi.dat")
    });
    let k: usize = match k_arg {
        None => 3,
        Some(v) => match v.parse::<usize>().ok().filter(|&n| n > 0) {
            Some(n) => n,
            None => {
                eprintln!("invalid --k value: {v}");
                std::process::exit(2);
            }
        },
    };
    let dialect = dialect_arg.unwrap_or_else(|| "darija".into());
    let params = params_arg.map(|p| p.replace(';', "\n"));
    let Some(mut kn) = Kanmli::open_for_eval(&model, params.as_deref()) else {
        eprintln!("cannot load {}", model.display());
        std::process::exit(1);
    };
    if let Some(w) = words_arg {
        let text = std::fs::read_to_string(&w).unwrap_or_else(|e| {
            eprintln!("{w}: {e}");
            std::process::exit(1);
        });
        let problems = kanmli_core::words::Words::parse(&text).1;
        if !problems.is_empty() {
            eprintln!("warning: {} problem(s) in {w} (ignored)", problems.len());
        }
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
    if let Some(spec) = pi_arg {
        let mut pi = [0f32; 6];
        for part in spec.split(',') {
            let Some((d, w)) = part.split_once('=') else {
                eprintln!("invalid --pi entry '{part}' (expected MSA=0.6,MAG=0.4)");
                std::process::exit(2);
            };
            let Some(idx) = ["MSA", "LEV", "EGY", "GLF", "IRQ", "MAG"]
                .iter()
                .position(|x| x.eq_ignore_ascii_case(d.trim()))
            else {
                eprintln!("unknown dialect in --pi: {d}");
                std::process::exit(2);
            };
            let weight: f32 = match w.trim().parse::<f32>() {
                Ok(v) if v.is_finite() && v >= 0.0 => v,
                _ => {
                    eprintln!("invalid weight in --pi: {w}");
                    std::process::exit(2);
                }
            };
            pi[idx] = weight;
        }
        let s: f32 = pi.iter().sum();
        if !(s.is_finite() && s > 0.0) {
            eprintln!("--pi weights must sum to a positive finite number");
            std::process::exit(2);
        }
        pi.iter_mut().for_each(|x| *x /= s);
        kn.set_posterior(pi);
    }
    let strip = t3a_engine::arabic::strip_marks;
    let (mut n, mut top1, mut hitk, mut mrr) = (0u32, 0u32, 0u32, 0f64);
    let mut misses = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(f).unwrap_or_else(|e| {
            eprintln!("{f}: {e}");
            std::process::exit(1);
        });
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 2 {
                continue;
            }
            let first = cols[0].trim();
            if first.eq_ignore_ascii_case("latin") || first.eq_ignore_ascii_case("arabizi") {
                continue;
            }
            if let Some(code) = &rows {
                let d = cols.get(2).copied().unwrap_or("");
                if !d.split(',').any(|x| x.trim().eq_ignore_ascii_case(code)) {
                    continue;
                }
            }
            let expected: Vec<String> = cols[1]
                .split('|')
                .map(|e| strip(e.trim()))
                .filter(|e| !e.is_empty())
                .collect();
            if expected.is_empty() {
                continue;
            }
            let raw = first;
            let cands = kn.candidates_for(raw);
            let got: Vec<String> = cands.iter().map(|c| strip(c)).collect();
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
    let pct = |x: u32| 100.0 * x as f64 / n.max(1) as f64;
    println!("| dialect | n | first choice | in first {k} | MRR |\n|---|---|---|---|---|");
    println!("| {dialect} | {n} | {:.1}% ({top1}) | {:.1}% ({hitk}) | {:.3} |", pct(top1), pct(hitk), mrr / n.max(1) as f64);
    if show_misses && !misses.is_empty() {
        println!("\nmisses (latin, expected, got top 3):\n{}", misses.join("\n"));
    }
}
