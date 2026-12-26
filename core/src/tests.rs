//! Tests over the real model (`models/type3arabi.dat`). They are skipped, with a message, if the model
//! is missing so that `cargo test` still runs on a checkout without it.

use super::*;
use std::ffi::CString;
use std::path::PathBuf;
use std::time::Instant;

fn model() -> Option<CString> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../models/type3arabi.dat");
    if !p.exists() {
        eprintln!("skipped: {} not found", p.display());
        return None;
    }
    Some(CString::new(p.to_str().unwrap()).unwrap())
}

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "kanmli-test-{}-{}-{}",
        name,
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn s(p: *const c_char) -> String {
    unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string()
}

/// The candidate texts of a list JSON, in order.
fn items(json: &str) -> Vec<String> {
    json.split("{\"t\":\"")
        .skip(1)
        .map(|part| part.split('"').next().unwrap().to_string())
        .collect()
}

fn field<'a>(json: &'a str, name: &str) -> &'a str {
    let pat = format!("\"{name}\":");
    let i = json.find(&pat).unwrap_or_else(|| panic!("{name} in {json}")) + pat.len();
    let rest = &json[i..];
    if let Some(r) = rest.strip_prefix('"') {
        &r[..r.find('"').unwrap()]
    } else {
        &rest[..rest.find([',', '}']).unwrap()]
    }
}

struct H(*mut Kanmli);
impl Drop for H {
    fn drop(&mut self) {
        unsafe { kanmli_close(self.0) }
    }
}

fn open(user: Option<&Path>) -> Option<H> {
    let m = model()?;
    let u = user.map(|p| CString::new(p.to_str().unwrap()).unwrap());
    let kn = unsafe { kanmli_open(m.as_ptr(), u.as_ref().map_or(std::ptr::null(), |c| c.as_ptr())) };
    assert!(!kn.is_null());
    Some(H(kn))
}

fn type_word(h: &H, w: &str) -> String {
    let mut last = String::new();
    for c in w.chars() {
        last = s(unsafe { kanmli_push(h.0, c as u32) });
    }
    last
}

#[test]
fn open_rejects_missing_model_and_null_handles_are_safe() {
    let bad = CString::new("/nonexistent/type3arabi.dat").unwrap();
    assert!(unsafe { kanmli_open(bad.as_ptr(), std::ptr::null()) }.is_null());
    assert!(unsafe { kanmli_open(std::ptr::null(), std::ptr::null()) }.is_null());
    let null: *mut Kanmli = std::ptr::null_mut();
    assert_eq!(s(unsafe { kanmli_push(null, 'a' as u32) }), "{}");
    assert_eq!(s(unsafe { kanmli_commit(null, 0, KANMLI_SPACE) }), "{}");
    unsafe { kanmli_reset(null) };
    unsafe { kanmli_close(null) };
    assert_eq!(unsafe { kanmli_dialect(null) }, u32::MAX);
}

#[test]
fn push_pop_list_and_raw_latin_last() {
    let Some(h) = open(None) else { return };
    let j = type_word(&h, "wach");
    assert_eq!(field(&j, "raw"), "wach");
    assert_eq!(field(&j, "dialect"), "MAG");
    let it = items(&j);
    assert_eq!(it[0], "واش", "{j}");
    assert_eq!(it.last().unwrap(), "wach");
    assert!(j.contains("\"k\":\"RawLatin\"}]"));
    let j = s(unsafe { kanmli_pop(h.0) });
    assert_eq!(field(&j, "raw"), "wac");
    for _ in 0..3 {
        unsafe { kanmli_pop(h.0) };
    }
    let j = s(unsafe { kanmli_list(h.0) });
    assert!(items(&j).is_empty(), "{j}");
}

#[test]
fn punctuation_is_not_accepted_into_a_word() {
    let Some(h) = open(None) else { return };
    type_word(&h, "daba");
    let j = s(unsafe { kanmli_push(h.0, '?' as u32) });
    assert_eq!(field(&j, "accepted"), "false");
    assert_eq!(field(&j, "raw"), "daba");
    assert_eq!(kanmli_arabic_punct('?' as u32), '؟' as u32);
    assert_eq!(kanmli_arabic_punct(',' as u32), '،' as u32);
    assert_eq!(kanmli_arabic_punct(';' as u32), '؛' as u32);
    assert_eq!(kanmli_arabic_punct('.' as u32), '.' as u32);
}

#[test]
fn required_sentences_with_space_only() {
    let Some(h) = open(None) else { return };
    let mut out = Vec::new();
    for w in "wach 3ndek lwa9t daba".split(' ') {
        type_word(&h, w);
        let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
        assert_eq!(field(&c, "space"), "true");
        out.push(field(&c, "t").to_string());
    }
    assert_eq!(out.join(" "), "واش عندك الوقت دابا");

    unsafe { kanmli_set_dialect(h.0, KANMLI_STANDARD) };
    unsafe { kanmli_clear_context(h.0) };
    let mut out = Vec::new();
    for w in "hal yumkin ta2jil almaw3id".split(' ') {
        type_word(&h, w);
        out.push(field(&s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) }), "t").to_string());
    }
    assert_eq!(out.join(" "), "هل يمكن تأجيل الموعد");
}

#[test]
fn commit_modes() {
    let Some(h) = open(None) else { return };
    type_word(&h, "daba");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_ENTER) });
    assert_eq!(field(&c, "space"), "false");
    assert_eq!(field(&c, "latin"), "daba");
    assert_eq!(field(&c, "arabic"), "true");

    type_word(&h, "Zoom");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_RAW_SPACE) });
    assert_eq!(field(&c, "t"), "Zoom");
    assert_eq!(field(&c, "space"), "true");
    assert_eq!(field(&c, "arabic"), "false");

    type_word(&h, "ok");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_RAW) });
    assert_eq!(field(&c, "t"), "ok");
    assert_eq!(field(&c, "space"), "false");

    // Nothing typed: an empty commit, not a crash.
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!(field(&c, "t"), "");
}

#[test]
fn digits_only_stay_a_number() {
    let Some(h) = open(None) else { return };
    let j = type_word(&h, "2026");
    assert_eq!(items(&j)[0], "2026", "{j}");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!(field(&c, "t"), "2026");
    assert_eq!(field(&c, "kind"), "Number");
}

#[test]
fn reopen_restores_list_and_rank() {
    let Some(h) = open(None) else { return };
    type_word(&h, "salam");
    let c = s(unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) });
    let latin = CString::new(field(&c, "latin")).unwrap();
    let j = s(unsafe { kanmli_reopen(h.0, latin.as_ptr(), 1) });
    assert_eq!(field(&j, "raw"), "salam");
    assert_eq!(field(&j, "sel"), "1");
    assert!(items(&j).len() >= 3);
}

#[test]
fn dialects_switch_and_rerank_the_open_word() {
    let Some(h) = open(None) else { return };
    assert_eq!(unsafe { kanmli_dialect(h.0) }, KANMLI_DARIJA);
    type_word(&h, "ila");
    unsafe { kanmli_set_dialect(h.0, KANMLI_STANDARD) };
    assert_eq!(unsafe { kanmli_dialect(h.0) }, KANMLI_STANDARD);
    let j = s(unsafe { kanmli_list(h.0) });
    assert_eq!(field(&j, "dialect"), "MSA");
    assert_eq!(field(&j, "raw"), "ila");
    unsafe { kanmli_set_dialect(h.0, KANMLI_AUTO) };
    assert_eq!(unsafe { kanmli_dialect(h.0) }, KANMLI_AUTO);
    unsafe { kanmli_set_dialect(h.0, 99) };
    assert_eq!(unsafe { kanmli_dialect(h.0) }, KANMLI_DARIJA);
}

/// The second-ranked candidate for `w`, then the list after choosing it once.
fn learn_second(h: &H, w: &str) -> String {
    let j = type_word(h, w);
    let second = items(&j)[1].clone();
    let c = s(unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) });
    assert_eq!(field(&c, "t"), second);
    second
}

#[test]
fn learning_survives_close_and_reopen_and_forget_wipes_it() {
    let dir = tempdir("learn");
    let second = {
        let Some(h) = open(Some(&dir)) else { return };
        let second = learn_second(&h, "salam");
        assert!(unsafe { kanmli_flush(h.0, 2000) });
        second
    };
    assert!(dir.join("journal.t3j").exists());
    {
        let h = open(Some(&dir)).unwrap();
        let j = type_word(&h, "salam");
        assert_eq!(items(&j)[0], second, "learned choice is first after reopen: {j}");
        unsafe { kanmli_reset(h.0) };
        unsafe { kanmli_forget(h.0) };
        let j = type_word(&h, "salam");
        assert_ne!(items(&j)[0], second, "forget wipes in memory");
        unsafe { kanmli_reset(h.0) };
        assert!(unsafe { kanmli_flush(h.0, 2000) });
    }
    {
        let h = open(Some(&dir)).unwrap();
        let j = type_word(&h, "salam");
        assert_ne!(items(&j)[0], second, "forget survives reopen: {j}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn learning_off_records_nothing() {
    let dir = tempdir("nolearn");
    {
        let Some(h) = open(Some(&dir)) else { return };
        unsafe { kanmli_set_learning(h.0, false) };
        learn_second(&h, "salam");
        assert!(unsafe { kanmli_flush(h.0, 500) });
    }
    let len = std::fs::metadata(dir.join("journal.t3j")).map_or(0, |m| m.len());
    assert_eq!(len, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn export_then_import_into_a_fresh_store() {
    let a = tempdir("exp-a");
    let b = tempdir("exp-b");
    let file = a.with_extension("t3learn");
    let Some(h) = open(Some(&a)) else { return };
    let second = learn_second(&h, "salam");
    let f = CString::new(file.to_str().unwrap()).unwrap();
    assert!(unsafe { kanmli_export(h.0, f.as_ptr()) });
    drop(h);
    let h = open(Some(&b)).unwrap();
    assert!(unsafe { kanmli_import(h.0, f.as_ptr()) } >= 1);
    let j = type_word(&h, "salam");
    assert_eq!(items(&j)[0], second);
    drop(h);
    for d in [&a, &b] {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = std::fs::remove_file(&file);
}

// ---------------------------------------------------------------------------------------------
// Learning from the final word (Kanmli 0.2)

fn journal_kinds(dir: &Path) -> Vec<(u8, String, String)> {
    let bytes = std::fs::read(dir.join("journal.t3j")).unwrap_or_default();
    let (chunks, _) = bytes.as_chunks::<{ t3a_engine::journal::RECORD_SIZE }>();
    chunks
        .iter()
        .filter_map(t3a_engine::journal::JournalRecord::from_bytes)
        .map(|r| (r.kind, r.latin_str().unwrap_or("").to_string(), r.arabic_str().unwrap_or("").to_string()))
        .collect()
}

fn top_for(h: &H, w: &str) -> String {
    unsafe { kanmli_clear_context(h.0) };
    let j = type_word(h, w);
    unsafe { kanmli_reset(h.0) };
    items(&j)[0].clone()
}

fn cs(s: &str) -> CString {
    CString::new(s).unwrap()
}

#[test]
fn space_on_the_top_word_is_a_weak_vote_written_after_the_window() {
    let dir = tempdir("weak");
    let Some(h) = open(Some(&dir)) else { return };
    let top = top_for(&h, "salam");
    type_word(&h, "salam");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!(field(&c, "weak"), "true");
    assert_eq!(field(&c, "key"), "salam");
    assert!(unsafe { kanmli_flush(h.0, 500) });
    assert!(journal_kinds(&dir).is_empty(), "nothing written inside the correction window");
    drop(h); // close writes the settled weak vote
    let k = journal_kinds(&dir);
    assert_eq!(k, vec![(7, "salam".to_string(), top.clone())]);
    let h = open(Some(&dir)).unwrap();
    assert_eq!(top_for(&h, "salam"), top);
    assert_eq!(s(unsafe { kanmli_recent(h.0, 5) }), "[]", "a weak vote is not a learned choice");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_explicit_pick_of_the_top_word_is_a_full_choice() {
    let dir = tempdir("pick0");
    let Some(h) = open(Some(&dir)) else { return };
    let top = top_for(&h, "salam");
    type_word(&h, "salam");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_PICK) });
    assert_eq!(field(&c, "weak"), "false");
    assert!(unsafe { kanmli_flush(h.0, 1000) });
    assert_eq!(journal_kinds(&dir), vec![(8, "salam".to_string(), top.clone())]);
    let r = s(unsafe { kanmli_recent(h.0, 5) });
    assert!(r.contains(&top), "{r}");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_correction_learns_the_final_word_and_cancels_the_weak_vote() {
    let dir = tempdir("correct");
    let Some(h) = open(Some(&dir)) else { return };
    let wrong = top_for(&h, "9dim");
    assert_ne!(wrong, "قديم", "precondition: the engine does not already give قديم");
    type_word(&h, "9dim");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    let key = field(&c, "key").to_string();
    assert!(unsafe { kanmli_correct(h.0, cs(&key).as_ptr(), cs(&wrong).as_ptr(), cs("قديم").as_ptr()) });
    drop(h);
    let k = journal_kinds(&dir);
    assert!(k.contains(&(8, "9dim".into(), "قديم".into())), "{k:?}");
    assert!(k.contains(&(2, "9dim".into(), wrong.clone())), "{k:?}");
    assert!(!k.iter().any(|r| r.0 == 7), "the weak vote for the wrong word was cancelled: {k:?}");
    let h = open(Some(&dir)).unwrap();
    assert_eq!(top_for(&h, "9dim"), "قديم", "the corrected word comes first after a restart");
    let r = s(unsafe { kanmli_recent(h.0, 1) });
    assert!(r.contains("قديم") && r.contains("9dim"), "{r}");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn correction_guards() {
    let dir = tempdir("guards");
    let Some(h) = open(Some(&dir)) else { return };
    let k = cs("bared");
    let w = cs("برد");
    for fin in ["برد", "بارد جدا", "bard", "مكتوبات", "برد2", ""] {
        assert!(!unsafe { kanmli_correct(h.0, k.as_ptr(), w.as_ptr(), cs(fin).as_ptr()) }, "{fin}");
    }
    unsafe { kanmli_set_learning(h.0, false) };
    assert!(!unsafe { kanmli_correct(h.0, k.as_ptr(), w.as_ptr(), cs("بارد").as_ptr()) });
    unsafe { kanmli_set_learning(h.0, true) };
    assert!(unsafe { kanmli_correct(h.0, k.as_ptr(), w.as_ptr(), cs("بارد").as_ptr()) });
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_journals_migrate_space_accepts_to_weak_votes() {
    use t3a_engine::journal::{JournalRecord, KIND_CHOOSE, KIND_NEGATIVE};
    let Some(probe) = open(None) else { return };
    let engine_top = top_for(&probe, "salam");
    let other = items(&type_word(&probe, "salam"))[1].clone();
    drop(probe);
    // Written by Kanmli 0.1: an explicit pick (CHOOSE + NEGATIVE, same second), then five plain
    // Space-accepts of the engine's top word (CHOOSE alone).
    let dir = tempdir("migrate");
    std::fs::create_dir_all(&dir).unwrap();
    let mut j = Vec::new();
    j.extend_from_slice(&JournalRecord::new(KIND_CHOOSE, 100, "salam", &other).unwrap().to_bytes());
    j.extend_from_slice(&JournalRecord::new(KIND_NEGATIVE, 100, "salam", &engine_top).unwrap().to_bytes());
    for t in 0..5 {
        j.extend_from_slice(&JournalRecord::new(KIND_CHOOSE, 200 + t, "salam", &engine_top).unwrap().to_bytes());
    }
    std::fs::write(dir.join("journal.t3j"), &j).unwrap();
    let h = open(Some(&dir)).unwrap();
    assert_eq!(top_for(&h, "salam"), other, "five old Space-accepts do not outweigh one explicit pick");
    let r = s(unsafe { kanmli_recent(h.0, 5) });
    assert!(r.contains(&other) && !r.contains(&engine_top), "{r}");
    drop(h);
    assert_eq!(std::fs::read(dir.join("journal.t3j")).unwrap()[..j.len()], j[..], "old records kept as they were");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn forget_one_item_and_forget_everything() {
    let dir = tempdir("forget-item");
    let Some(h) = open(Some(&dir)) else { return };
    let engine_top = top_for(&h, "salam");
    type_word(&h, "salam");
    let second = {
        let j = s(unsafe { kanmli_list(h.0) });
        items(&j)[1].clone()
    };
    unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) };
    assert_eq!(top_for(&h, "salam"), second);
    unsafe { kanmli_forget_item(h.0, cs("salam").as_ptr(), cs(&second).as_ptr()) };
    assert_eq!(s(unsafe { kanmli_recent(h.0, 5) }), "[]");
    assert_eq!(top_for(&h, "salam"), engine_top);
    drop(h);
    let h = open(Some(&dir)).unwrap();
    assert_eq!(top_for(&h, "salam"), engine_top, "the removal survives a restart");
    type_word(&h, "daba");
    unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) };
    assert_ne!(s(unsafe { kanmli_recent(h.0, 5) }), "[]");
    unsafe { kanmli_forget(h.0) };
    assert_eq!(s(unsafe { kanmli_recent(h.0, 5) }), "[]");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn letters_for_a_letter_typed_inside_a_word() {
    let Some(h) = open(None) else { return };
    let letters = |l: &str, pos: u32| items(&s(unsafe { kanmli_letters(h.0, cs(l).as_ptr(), pos) }));
    let a = letters("a", 1);
    assert_eq!(a[0], "ا", "{a:?}");
    assert!(a.contains(&"ى".to_string()) && a.contains(&"ع".to_string()), "{a:?}");
    let t = letters("t", 1);
    for x in ["ت", "ط", "ة"] {
        assert!(t.contains(&x.to_string()), "{t:?}");
    }
    let sl = letters("s", 1);
    assert!(sl[..2].contains(&"س".to_string()) && sl.contains(&"ص".to_string()), "{sl:?}");
    assert!(letters("o", 1).contains(&"و".to_string()));
    assert!(letters("ch", 1).contains(&"ش".to_string()));
    assert!(letters("h", 2).contains(&"ه".to_string()));
    assert!(a.iter().all(|x| !x.is_empty() && x.chars().count() <= 2));
}

// ---------------------------------------------------------------------------------------------
// Writing profiles, the base layer and the score (Kanmli 0.3)

/// A test root with the user folder inside it (backups go to `<root>/backups`).
fn nested(name: &str) -> (PathBuf, PathBuf) {
    let root = tempdir(name);
    (root.clone(), root.join("user"))
}

fn num(j: &str, name: &str) -> i64 {
    field(j, name).parse().unwrap_or_else(|_| panic!("{name} in {j}"))
}

fn write_profile(path: &Path, lines: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("Kanmli writing profile\t1\nname\tTest\n{lines}")).unwrap();
}

fn load(h: &H, path: &Path, as_base: bool) -> String {
    s(unsafe { kanmli_load_profile(h.0, cs(path.to_str().unwrap()).as_ptr(), as_base) })
}

fn backups(root: &Path) -> usize {
    std::fs::read_dir(root.join("backups")).map_or(0, |d| d.count())
}

/// The first choice for each key in Darija and in standard Arabic.
fn tops(h: &H, keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for p in [KANMLI_DARIJA, KANMLI_STANDARD] {
        unsafe { kanmli_set_dialect(h.0, p) };
        for k in keys {
            out.push(format!("{k}:{}", top_for(h, k)));
        }
    }
    unsafe { kanmli_set_dialect(h.0, KANMLI_DARIJA) };
    out
}

#[test]
fn a_saved_profile_gives_the_same_first_choices_in_a_fresh_store() {
    let (root, a) = nested("prof-save");
    let b = root.join("friend/user");
    let file = root.join("My writing.kanmli");
    let listing = root.join("My writing listing.txt");
    let Some(h) = open(Some(&a)) else { return };
    let stock = tops(&h, &["salam", "daba", "bghit", "wach", "9dim", "hello", "kifach", "mzyan"]);
    for w in ["salam", "daba", "bghit", "wach"] {
        learn_second(&h, w);
    }
    type_word(&h, "9dim");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    let (key, wrong) = (field(&c, "key").to_string(), field(&c, "t").to_string());
    assert!(unsafe { kanmli_correct(h.0, cs(&key).as_ptr(), cs(&wrong).as_ptr(), cs("قديم").as_ptr()) });
    type_word(&h, "hello");
    unsafe { kanmli_commit(h.0, 0, KANMLI_RAW_SPACE) };
    for _ in 0..3 {
        for w in ["kifach", "mzyan"] {
            type_word(&h, w);
            unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) };
        }
    }
    drop(h); // writes the settled weak votes
    let h = open(Some(&a)).unwrap();
    let keys = ["salam", "daba", "bghit", "wach", "9dim", "hello", "kifach", "mzyan"];
    let learned = tops(&h, &keys);
    assert_ne!(learned, stock, "precondition: learning changed some first choices");
    let j = s(unsafe {
        kanmli_save_profile(
            h.0,
            cs(file.to_str().unwrap()).as_ptr(),
            cs(listing.to_str().unwrap()).as_ptr(),
            cs("My writing").as_ptr(),
        )
    });
    assert_eq!(field(&j, "ok"), "true", "{j}");
    drop(h);

    // The file: a header, then four columns per entry; nothing the stock engine already shows first.
    let text = std::fs::read_to_string(&file).unwrap();
    let data: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(data[0], "Kanmli writing profile\t1");
    assert_eq!(data[1], "name\tMy writing");
    assert!(data[2..].iter().all(|l| l.split('\t').count() == 4), "{text}");
    assert!(data.iter().any(|l| l.starts_with("9dim\tقديم\tchosen")), "{text}");
    assert!(data.iter().any(|l| l.starts_with("hello\t-\tlatin")), "{text}");
    assert!(!data.iter().any(|l| l.starts_with("kifach\t") || l.starts_with("mzyan\t")), "{text}");
    let list = std::fs::read_to_string(&listing).unwrap();
    assert!(list.contains("9dim  →  قديم") && list.contains("Kept in Latin"), "{list}");

    // A fresh store with the profile as its base ranks the same first choices.
    let h = open(Some(&b)).unwrap();
    let j = load(&h, &file, true);
    assert_eq!(field(&j, "ok"), "true", "{j}");
    assert_eq!(tops(&h, &keys), learned);
    assert_eq!(s(unsafe { kanmli_recent(h.0, 5) }), "[]", "the base is not personal learning");
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn personal_learning_wins_over_the_base_and_forget_keeps_the_base() {
    let (root, dir) = nested("prof-base");
    let file = root.join("base.kanmli");
    write_profile(&file, "9dim\tقديم\tchosen\t1\n");
    let Some(h) = open(Some(&dir)) else { return };
    let stock = top_for(&h, "9dim");
    assert_ne!(stock, "قديم", "precondition");
    let j = load(&h, &file, true);
    assert_eq!((field(&j, "ok"), num(&j, "entries")), ("true", 1), "{j}");
    let info = s(unsafe { kanmli_base_info(h.0) });
    assert_eq!((field(&info, "name"), num(&info, "entries"), field(&info, "source")), ("Test", 1, "own"));
    assert_eq!(top_for(&h, "9dim"), "قديم");

    // A personal pick of another word wins over the base.
    let list = type_word(&h, "9dim");
    let other = items(&list)[1].clone();
    unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) };
    assert_eq!(top_for(&h, "9dim"), other);
    assert!(s(unsafe { kanmli_recent(h.0, 5) }).contains(&other));
    // Forgetting that choice brings the base back.
    unsafe { kanmli_forget_item(h.0, cs("9dim").as_ptr(), cs(&other).as_ptr()) };
    assert_eq!(top_for(&h, "9dim"), "قديم");
    // Forget everything clears the personal learning only.
    type_word(&h, "9dim");
    unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) };
    unsafe { kanmli_forget(h.0) };
    assert_eq!(s(unsafe { kanmli_recent(h.0, 5) }), "[]");
    assert_eq!(top_for(&h, "9dim"), "قديم");
    drop(h);
    let h = open(Some(&dir)).unwrap();
    assert_eq!(top_for(&h, "9dim"), "قديم", "the base survives a restart");
    // Removing the base is its own action, with a backup first.
    let before = backups(&root);
    assert!(unsafe { kanmli_remove_base(h.0) });
    assert_eq!(backups(&root), before + 1);
    assert_eq!(top_for(&h, "9dim"), stock);
    assert_eq!(field(&s(unsafe { kanmli_base_info(h.0) }), "source"), "none");
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_base_outlasts_a_year_of_personal_typing() {
    use t3a_engine::journal::{JournalRecord, KIND_CONFIRM};
    let (root, dir) = nested("prof-year");
    write_profile(&dir.join("base.kanmli"), "9dim\tقديم\tchosen\t1\n");
    // A year-old journal past the compaction size (256 KB).
    let year_ago = (score::now_unix() - 366 * 86_400) as u32;
    let mut j = Vec::new();
    for i in 0..2100 {
        let r = JournalRecord::new(KIND_CONFIRM, year_ago + i, &format!("w{}", i % 700), "كلمة").unwrap();
        j.extend_from_slice(&r.to_bytes());
    }
    std::fs::write(dir.join("journal.t3j"), &j).unwrap();
    let Some(h) = open(Some(&dir)) else { return };
    assert_eq!(top_for(&h, "9dim"), "قديم");
    type_word(&h, "salam");
    unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) }; // one more record: the writer compacts
    assert!(unsafe { kanmli_flush(h.0, 2000) });
    drop(h);
    std::thread::sleep(Duration::from_millis(300));
    assert!(dir.join("snapshot.t3u").exists(), "the journal was compacted");
    let h = open(Some(&dir)).unwrap();
    assert_eq!(top_for(&h, "9dim"), "قديم", "the base is still first");
    assert_eq!(top_for(&h, "w7"), "كلمة", "and the old personal learning is still there");
    assert_eq!(num(&s(unsafe { kanmli_base_info(h.0) }), "entries"), 1);
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_packaged_base_applies_until_removed_and_profiles_merge_into_own_learning() {
    let (root, dir) = nested("prof-bundled");
    let packaged = root.join("app/base.kanmli");
    write_profile(&packaged, "9dim\tقديم\tchosen\t1\n");
    let Some(h) = open(Some(&dir)) else { return };
    let stock = top_for(&h, "9dim");
    unsafe { kanmli_set_bundled_base(h.0, cs(packaged.to_str().unwrap()).as_ptr()) };
    assert_eq!(field(&s(unsafe { kanmli_base_info(h.0) }), "source"), "bundled");
    assert_eq!(top_for(&h, "9dim"), "قديم");
    assert!(unsafe { kanmli_remove_base(h.0) });
    assert_eq!(top_for(&h, "9dim"), stock);
    drop(h);
    let h = open(Some(&dir)).unwrap();
    unsafe { kanmli_set_bundled_base(h.0, cs(packaged.to_str().unwrap()).as_ptr()) };
    assert_eq!(top_for(&h, "9dim"), stock, "a removed packaged base stays off");
    // Merged into the personal learning instead: it shows in "Recently learned".
    let j = load(&h, &packaged, false);
    assert_eq!(field(&j, "ok"), "true", "{j}");
    assert_eq!(field(&s(unsafe { kanmli_base_info(h.0) }), "source"), "none");
    assert_eq!(top_for(&h, "9dim"), "قديم");
    assert!(s(unsafe { kanmli_recent(h.0, 5) }).contains("قديم"));
    // A file that is not a profile is refused with a reason.
    let bad = root.join("bad.txt");
    std::fs::write(&bad, "hello").unwrap();
    let j = load(&h, &bad, true);
    assert_eq!(field(&j, "ok"), "false");
    assert!(!field(&j, "error").is_empty());
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn use_my_writing_as_the_base_folds_learning_in_and_keeps_it() {
    let (root, dir) = nested("prof-fold");
    let Some(h) = open(Some(&dir)) else { return };
    let second = learn_second(&h, "salam");
    let j = s(unsafe { kanmli_use_as_base(h.0) });
    assert_eq!(field(&j, "ok"), "true", "{j}");
    assert!(num(&j, "entries") >= 1);
    assert_eq!(backups(&root), 1, "a backup is made first");
    assert!(s(unsafe { kanmli_recent(h.0, 5) }).contains(&second), "the personal learning stays");
    unsafe { kanmli_forget(h.0) };
    assert_eq!(top_for(&h, "salam"), second, "after Forget everything, the base still has it");
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_score_counts_words_and_first_choices_only() {
    let (root, dir) = nested("score");
    let Some(h) = open(Some(&dir)) else { return };
    type_word(&h, "salam");
    unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) }; // first suggestion kept (once it settles)
    learn_second(&h, "daba"); // another suggestion picked
    type_word(&h, "9dim");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    let wrong = field(&c, "t").to_string();
    assert!(unsafe { kanmli_correct(h.0, cs("9dim").as_ptr(), cs(&wrong).as_ptr(), cs("قديم").as_ptr()) });
    unsafe { kanmli_set_learning(h.0, false) };
    type_word(&h, "bghit");
    unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) }; // learning off: not counted
    drop(h);
    let h = open(Some(&dir)).unwrap();
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (3, 1, 1, 1),
        "{sc}"
    );
    let file = std::fs::read_to_string(dir.join("score.tsv")).unwrap();
    for l in file.lines().filter(|l| !l.starts_with('#')) {
        assert!(l.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '\t'), "numbers only: {l}");
    }
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

// Dialects and the default word list (Kanmli 0.4)

#[test]
fn every_dialect_has_its_own_ranking_and_learning_is_shared_across_dialects() {
    let dir = tempdir("dialects");
    let Some(h) = open(Some(&dir)) else { return };
    for (d, code) in [
        (KANMLI_DARIJA, "MAG"),
        (KANMLI_STANDARD, "MSA"),
        (KANMLI_EGYPTIAN, "EGY"),
        (KANMLI_LEVANTINE, "LEV"),
        (KANMLI_GULF, "GLF"),
        (KANMLI_IRAQI, "IRQ"),
    ] {
        unsafe { kanmli_set_dialect(h.0, d) };
        assert_eq!(unsafe { kanmli_dialect(h.0) }, d);
        let j = type_word(&h, "ila");
        assert_eq!(field(&j, "dialect"), code);
        unsafe { kanmli_reset(h.0) };
    }
    // Automatic starts from the engine's default prior.
    unsafe { kanmli_set_dialect(h.0, KANMLI_AUTO) };
    assert_eq!(field(&type_word(&h, "ila"), "dialect"), argmax(&DEFAULT_PRIOR).code());
    unsafe { kanmli_reset(h.0) };
    // The dialects rank differently: at least one everyday word changes its first choice.
    let words = ["ila", "kifach", "ezzayak", "shlonak", "bdi", "wach", "3ayez", "7aga"];
    let rank = |d: u32| {
        unsafe { kanmli_set_dialect(h.0, d) };
        words.iter().map(|w| top_for(&h, w)).collect::<Vec<_>>()
    };
    let (mag, egy, lev) = (rank(KANMLI_DARIJA), rank(KANMLI_EGYPTIAN), rank(KANMLI_LEVANTINE));
    assert!(mag != egy && egy != lev, "{mag:?} {egy:?} {lev:?}");
    // A choice learned in one dialect comes first in every dialect: learning is filed by spelling.
    unsafe { kanmli_set_dialect(h.0, KANMLI_DARIJA) };
    let chosen = learn_second(&h, "9dim");
    for d in [KANMLI_STANDARD, KANMLI_EGYPTIAN, KANMLI_LEVANTINE, KANMLI_GULF, KANMLI_IRAQI, KANMLI_AUTO, KANMLI_DARIJA] {
        unsafe { kanmli_set_dialect(h.0, d) };
        assert_eq!(top_for(&h, "9dim"), chosen, "dialect {d}");
    }
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

const SAMPLE_WORDS: &str = "# a sample list for the tests\nlatin\tarabic\tkind\tdialects\n\
    9dim\tقديم\tword\tMAG\n\
    blablaz\tبلابلاز\tname\tall\n\
    zorzor\tعصفور\tword\tEGY,LEV\n";

fn set_words(h: &H, path: &Path, text: &str) -> i32 {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    unsafe { kanmli_set_default_words(h.0, cs(path.to_str().unwrap()).as_ptr()) }
}

#[test]
fn default_words_come_first_in_their_dialects_under_the_base_and_personal_learning() {
    let (root, dir) = nested("words");
    let list = root.join("default-words.tsv");
    let Some(stock) = open(None) else { return };
    let stock_top = |d: u32, w: &str| {
        unsafe { kanmli_set_dialect(stock.0, d) };
        top_for(&stock, w)
    };
    let (stock_9dim_mag, stock_9dim_msa) = (stock_top(KANMLI_DARIJA, "9dim"), stock_top(KANMLI_STANDARD, "9dim"));
    assert_ne!(stock_9dim_mag, "قديم", "precondition");
    let h = open(Some(&dir)).unwrap();
    assert_eq!(set_words(&h, &list, SAMPLE_WORDS), 3);
    let info = s(unsafe { kanmli_default_words_info(h.0) });
    assert_eq!((num(&info, "words"), num(&info, "names")), (2, 1));

    // In Darija: the listed word first, also one the dictionary does not have.
    assert_eq!(top_for(&h, "9dim"), "قديم");
    assert_eq!(top_for(&h, "blablaz"), "بلابلاز");
    assert_ne!(top_for(&h, "zorzor"), "عصفور", "an Egyptian and Levantine row does not apply in Darija");
    // In standard Arabic: only the rows for all dialects.
    unsafe { kanmli_set_dialect(h.0, KANMLI_STANDARD) };
    assert_eq!(top_for(&h, "9dim"), stock_9dim_msa);
    assert_eq!(top_for(&h, "blablaz"), "بلابلاز");
    unsafe { kanmli_set_dialect(h.0, KANMLI_LEVANTINE) };
    assert_eq!(top_for(&h, "zorzor"), "عصفور");
    unsafe { kanmli_set_dialect(h.0, KANMLI_DARIJA) };

    // A base profile wins over the list, and removing it brings the list back.
    let base = root.join("base.kanmli");
    write_profile(&base, &format!("9dim\t{stock_9dim_mag}\tchosen\t1\n"));
    assert_eq!(field(&load(&h, &base, true), "ok"), "true");
    assert_eq!(top_for(&h, "9dim"), stock_9dim_mag);
    assert!(unsafe { kanmli_remove_base(h.0) });
    assert_eq!(top_for(&h, "9dim"), "قديم");

    // A personal pick wins; forgetting everything brings the list back (it is not learning).
    let list_json = type_word(&h, "9dim");
    let other = items(&list_json)[1].clone();
    unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) };
    assert_eq!(top_for(&h, "9dim"), other);
    unsafe { kanmli_forget(h.0) };
    assert_eq!(top_for(&h, "9dim"), "قديم");
    // Turning a listed word down (Esc keeps the Latin) wins too.
    type_word(&h, "blablaz");
    unsafe { kanmli_commit(h.0, 0, KANMLI_RAW_SPACE) };
    assert_eq!(top_for(&h, "blablaz"), "blablaz");
    unsafe { kanmli_forget(h.0) };

    // The words are matched on the whole spelling: not behind a prefix typed in the same word.
    assert_ne!(top_for(&h, "wblablaz"), "وبلابلاز");

    // A header-only list changes nothing.
    assert_eq!(set_words(&h, &list, "latin\tarabic\tkind\tdialects\n"), 0);
    assert_eq!(top_for(&h, "9dim"), stock_9dim_mag);
    // An unreadable file means no list.
    assert_eq!(unsafe { kanmli_set_default_words(h.0, cs("/nonexistent/words.tsv").as_ptr()) }, -1);
    assert_eq!(top_for(&h, "blablaz"), stock_top(KANMLI_DARIJA, "blablaz"));
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn in_automatic_the_default_words_follow_the_guessed_dialect() {
    let (root, dir) = nested("words-auto");
    let Some(h) = open(Some(&dir)) else { return };
    set_words(&h, &root.join("w.tsv"), SAMPLE_WORDS);
    unsafe { kanmli_set_dialect(h.0, KANMLI_AUTO) };
    unsafe { kanmli_set_learning(h.0, false) };
    assert_eq!(top_for(&h, "blablaz"), "بلابلاز", "rows for all dialects apply from the start");
    // Typing Darija moves the guess to Darija, and the Darija rows apply.
    for _ in 0..4 {
        for w in ["wach", "bghit", "daba", "kifach", "mzyan", "bzaf"] {
            type_word(&h, w);
            unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) };
        }
    }
    assert_eq!(field(&type_word(&h, "ila"), "dialect"), "MAG");
    unsafe { kanmli_reset(h.0) };
    assert_eq!(top_for(&h, "9dim"), "قديم");
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn profiles_and_base_files_saved_by_version_0_3_still_load() {
    let (root, dir) = nested("legacy");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("base.lyprofile"), "LocalYamli writing profile\t1\nname\tOld\n9dim\tقديم\tchosen\t1\n").unwrap();
    let Some(h) = open(Some(&dir)) else { return };
    let info = s(unsafe { kanmli_base_info(h.0) });
    assert_eq!((field(&info, "name"), field(&info, "source")), ("Old", "own"));
    assert_eq!(top_for(&h, "9dim"), "قديم");
    let old = root.join("My writing.lyprofile");
    std::fs::write(&old, "LocalYamli writing profile\t1\nbard\tبارد\tchosen\t1\n").unwrap();
    let j = s(unsafe { kanmli_check_profile(h.0, cs(old.to_str().unwrap()).as_ptr()) });
    assert_eq!((field(&j, "ok"), num(&j, "entries")), ("true", 1), "{j}");
    // Loading it as the base writes the new file name and drops the old one.
    assert_eq!(field(&load(&h, &old, true), "ok"), "true");
    assert!(dir.join("base.kanmli").exists() && !dir.join("base.lyprofile").exists());
    assert_eq!(top_for(&h, "bard"), "بارد");
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------------------------
// Audit regression tests

#[test]
fn raw_first_space_does_not_queue_weak_raw_latin_and_flush_handles_dropped_key() {
    let dir = tempdir("raw-first-flush");
    let Some(h) = open(Some(&dir)) else { return };
    type_word(&h, "salam");
    unsafe { kanmli_commit(h.0, 0, KANMLI_RAW) };
    assert!(unsafe { kanmli_flush(h.0, 500) });

    // Reopening shows RawLatin at index 0; pressing Space on index 0 keeps Latin without weak vote.
    let j = type_word(&h, "salam");
    assert_eq!(items(&j)[0], "salam", "RawLatin should be first: {j}");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!(field(&c, "t"), "salam");
    assert_eq!(field(&c, "weak"), "false", "Space on RawLatin must not queue weak vote: {c}");

    // A >32-byte key is rejected by kanmli_correct and dropped by the journal writer; flush must still return promptly.
    let long_key = "a".repeat(33);
    assert!(!unsafe { kanmli_correct(h.0, cs(&long_key).as_ptr(), cs("سلم").as_ptr(), cs("سلام").as_ptr()) });
    unsafe { (*h.0).store.as_ref().unwrap().record_confirm(&long_key, "سلام", Some("سلم")) };
    assert!(unsafe { kanmli_flush(h.0, 500) });
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kanmli_forget_removes_plaintext_journal_and_snapshot_from_disk() {
    let dir = tempdir("forget-wipe");
    let Some(h) = open(Some(&dir)) else { return };
    type_word(&h, "salam");
    unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) };
    assert!(unsafe { kanmli_flush(h.0, 500) });
    assert!(dir.join("journal.t3j").exists() || dir.join("snapshot.t3u").exists());
    unsafe { kanmli_forget(h.0) };
    assert!(unsafe { kanmli_flush(h.0, 500) });
    assert!(!dir.join("journal.t3j").exists(), "journal.t3j should be deleted");
    assert!(!dir.join("snapshot.t3u").exists(), "snapshot.t3u should be deleted");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn moroccan_gaf_u0763_is_accepted_and_profile_sanitizes_and_bounds_entries() {
    let (root, dir) = nested("gaf-profile");
    let Some(h) = open(Some(&dir)) else { return };
    assert!(
        unsafe { kanmli_correct(h.0, cs("negliza").as_ptr(), cs("نكليزية").as_ptr(), cs("نݣليزية").as_ptr()) },
        "U+0763 (ݣ) must be accepted by kanmli_correct"
    );
    assert!(
        !unsafe { kanmli_correct(h.0, cs("brd").as_ptr(), cs("برد").as_ptr(), cs("بـرد").as_ptr()) },
        "tatweel U+0640 must be rejected by kanmli_correct"
    );
    assert!(unsafe { kanmli_flush(h.0, 500) });

    let (p, _skipped) = crate::profile::Profile::parse(
        "Kanmli writing profile\t1\n\
         name\tAlice\r\nInjected\n\
         negliza\tنݣليزية\tchosen\t1\n\
         bad\t\u{202e}سلم\tchosen\t1\n\
         عربي\tسلام\tchosen\t1\n",
    )
    .unwrap();
    assert!(!p.name.contains('\n') && !p.name.contains('\r'), "name must be sanitized: {:?}", p.name);
    assert!(p.keys.contains_key("negliza"));
    assert!(!p.keys.contains_key("bad"), "bidi override must be rejected");
    assert!(!p.keys.contains_key("عربي"), "non-Latin key must be rejected");
    let written = p.write();
    let (p2, _) = crate::profile::Profile::parse(&written).unwrap();
    assert!(p2.keys.contains_key("negliza"));

    // Save/check oversized file (>4 MiB) is rejected cleanly.
    std::fs::create_dir_all(&root).unwrap();
    let big = root.join("big.kanmli");
    std::fs::write(&big, vec![b'a'; 4 * 1024 * 1024 + 10]).unwrap();
    let j = s(unsafe { kanmli_check_profile(h.0, cs(big.to_str().unwrap()).as_ptr()) });
    assert_eq!(field(&j, "ok"), "false", "oversized profile must fail: {j}");

    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn save_profile_preserves_explicit_override_of_default_words() {
    let (root, dir) = nested("save-override");
    let Some(h) = open(Some(&dir)) else { return };
    set_words(&h, &root.join("w.tsv"), "latin\tarabic\tkind\tdialects\nb3id\tبعيد\tword\tMAG\n");
    assert_eq!(top_for(&h, "b3id"), "بعيد");
    assert!(unsafe { kanmli_correct(h.0, cs("b3id").as_ptr(), cs("بعيد").as_ptr(), cs("بعد").as_ptr()) });
    assert!(unsafe { kanmli_flush(h.0, 500) });
    assert_eq!(top_for(&h, "b3id"), "بعد");

    let out = root.join("out.kanmli");
    let listing = root.join("out - listing.txt");
    let j = s(unsafe {
        kanmli_save_profile(
            h.0,
            cs(out.to_str().unwrap()).as_ptr(),
            cs(listing.to_str().unwrap()).as_ptr(),
            cs("Test\nName").as_ptr(),
        )
    });
    assert_eq!(field(&j, "ok"), "true", "{j}");
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("b3id\tبعد\tchosen\t1"), "override missing from profile:\n{text}");
    assert!(!text.contains("Test\nName"), "newline leaked into profile name:\n{text}");
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn score_counts_replacement_commit_once_and_layered_sticky_respects_rejection() {
    let dir = tempdir("score-once");
    let Some(h) = open(Some(&dir)) else { return };
    type_word(&h, "9dim");
    unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) };
    // Reopen and pick candidate 1 (Route a: replacing last committed word).
    let j = type_word(&h, "9dim");
    let alt = items(&j)[1].clone();
    unsafe { kanmli_reopen(h.0, cs("9dim").as_ptr(), 0) };
    unsafe { kanmli_commit(h.0, 1, KANMLI_PICK) };
    assert!(unsafe { kanmli_correct(h.0, cs("9dim").as_ptr(), cs("قدم").as_ptr(), cs(&alt).as_ptr()) });
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!((num(&sc, "committed"), num(&sc, "kept"), num(&sc, "corrected")), (1, 0, 1), "{sc}");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);

    // Layered::sticky must stop on a higher layer that explicitly rejected a word (even without choice).
    use t3a_engine::user::{Layered, MemoryUser, UserScorer};
    let mut base = MemoryUser::new();
    base.record("k", "ب", 1, true, None);
    let mut top = MemoryUser::new();
    top.record_negative("k", "ب");
    let layered = Layered { layers: &[&top, &base] };
    assert!(layered.sticky("k").is_none(), "higher layer rejection must block lower layer sticky");
}

#[test]
fn standard_mode_preserves_doubled_sun_letter_article_baseline() {
    let Some(h) = open(None) else { return };
    unsafe { kanmli_set_dialect(h.0, KANMLI_STANDARD) };
    assert_eq!(top_for(&h, "ssou9"), "السوق");
}

#[test]
fn live_score_counts_kept_immediately_and_survives_flush_and_close() {
    let dir = tempdir("score-live");
    let Some(h) = open(Some(&dir)) else { return };
    for w in ["salam", "daba", "wach"] {
        type_word(&h, w);
        let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
        assert_eq!(field(&c, "weak"), "true", "{c}");
    }
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (3, 3, 0, 0),
        "weak first-choice commits must count as kept immediately: {sc}"
    );
    drop(h);
    let h = open(Some(&dir)).unwrap();
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (3, 3, 0, 0),
        "closing must not double-count kept: {sc}"
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn score_in_place_correction_undoes_optimistic_kept_before_and_after_close() {
    let dir = tempdir("score-route-b");
    let Some(h) = open(Some(&dir)) else { return };
    type_word(&h, "9dim");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!(field(&c, "weak"), "true", "{c}");
    let wrong = field(&c, "t").to_string();
    assert!(unsafe { kanmli_correct(h.0, cs("9dim").as_ptr(), cs(&wrong).as_ptr(), cs("قديم").as_ptr()) });
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (1, 0, 0, 1),
        "before close: {sc}"
    );
    drop(h);
    let h = open(Some(&dir)).unwrap();
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (1, 0, 0, 1),
        "after close: {sc}"
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn score_weak_replacement_correction_does_not_double_count_or_leave_pending_vote() {
    let (root, dir) = nested("score-weak-replace");
    let Some(h) = open(Some(&dir)) else { return };
    type_word(&h, "9dim");
    let c1 = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!(field(&c1, "weak"), "true", "{c1}");
    let wrong = field(&c1, "t").to_string();
    assert_ne!(wrong, "قديم");

    // Promote قديم via default words and reopen 9dim (Route c) so a plain-Space commit yields `fin` as weak.
    set_words(&h, &root.join("w.tsv"), "latin\tarabic\tkind\tdialects\n9dim\tقديم\tword\tMAG\n");
    unsafe { kanmli_reopen(h.0, cs("9dim").as_ptr(), 0) };
    let c2 = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!((field(&c2, "t"), field(&c2, "weak")), ("قديم", "true"), "{c2}");

    assert!(unsafe { kanmli_correct(h.0, cs("9dim").as_ptr(), cs(&wrong).as_ptr(), cs("قديم").as_ptr()) });
    assert!(
        unsafe { (*h.0).learner.pending.is_empty() },
        "replacement weak vote must be cancelled from learner"
    );
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (1, 0, 0, 1),
        "before close: {sc}"
    );
    drop(h);
    let h = open(Some(&dir)).unwrap();
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (1, 0, 0, 1),
        "after close: {sc}"
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn score_cancel_weak_then_correct_does_not_double_undo() {
    let dir = tempdir("score-cancel-weak-correct");
    let Some(h) = open(Some(&dir)) else { return };
    let list = type_word(&h, "9dim");
    let alt = items(&list)[1].clone();
    let c1 = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!(field(&c1, "weak"), "true", "{c1}");
    let wrong = field(&c1, "t").to_string();

    // Mimic Composer::reopenAfterBackspace: cancel weak vote before reopening and replacing.
    assert!(unsafe { kanmli_cancel_weak(h.0, cs("9dim").as_ptr(), cs(&wrong).as_ptr()) });
    let sc_mid = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc_mid, "committed"), num(&sc_mid, "kept"), num(&sc_mid, "picked"), num(&sc_mid, "corrected")),
        (1, 0, 0, 0),
        "cancel_weak must undo optimistic kept once: {sc_mid}"
    );
    unsafe { kanmli_reopen(h.0, cs("9dim").as_ptr(), 0) };
    unsafe { kanmli_commit(h.0, 1, KANMLI_PICK) };
    assert!(unsafe { kanmli_correct(h.0, cs("9dim").as_ptr(), cs(&wrong).as_ptr(), cs(&alt).as_ptr()) });

    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (1, 0, 0, 1),
        "before close: {sc}"
    );
    drop(h);
    let h = open(Some(&dir)).unwrap();
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (1, 0, 0, 1),
        "after close: {sc}"
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn score_route_c_different_latin_key_cancels_replacement_weak_vote() {
    let (root, dir) = nested("score-route-c-diff-key");
    let Some(h) = open(Some(&dir)) else { return };

    type_word(&h, "9dim");
    let c1 = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!(field(&c1, "weak"), "true", "{c1}");
    let wrong = field(&c1, "t").to_string();
    assert_ne!(wrong, "قديم");

    // Reopen, erase to empty (pop), and retype under a distinct Latin key (`qdim` != `9dim`).
    set_words(&h, &root.join("w.tsv"), "latin\tarabic\tkind\tdialects\nqdim\tقديم\tword\tMAG\n");
    unsafe { kanmli_reopen(h.0, cs("9dim").as_ptr(), 0) };
    for _ in 0..4 {
        unsafe { kanmli_pop(h.0) };
    }
    type_word(&h, "qdim");
    let c2 = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!((field(&c2, "key"), field(&c2, "t"), field(&c2, "weak")), ("qdim", "قديم", "true"), "{c2}");

    assert!(unsafe { kanmli_correct(h.0, cs("9dim").as_ptr(), cs(&wrong).as_ptr(), cs("قديم").as_ptr()) });
    assert!(
        unsafe { (*h.0).learner.pending.is_empty() },
        "replacement weak vote under qdim must be cancelled"
    );
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (1, 0, 0, 1),
        "before close: {sc}"
    );
    drop(h);
    let h = open(Some(&dir)).unwrap();
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (1, 0, 0, 1),
        "after close: {sc}"
    );
    let kinds = journal_kinds(&dir);
    assert!(
        !kinds.iter().any(|(k, l, w)| *k == 7 && l == "qdim" && w == "قديم"),
        "stale weak vote for (qdim, قديم) leaked into journal: {kinds:?}"
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn flush_returns_at_once_after_the_journal_was_compacted() {
    let dir = tempdir("flush-after-compact");
    let Some(h) = open(Some(&dir)) else { return };
    // Push >256 KiB (2,048 x 128 B records) so the writer compacts and truncates journal.t3j.
    let store = unsafe { (*h.0).store.as_ref().unwrap() };
    for i in 0..2_100u32 {
        store.record_confirm(&format!("w{i}"), "سلام", None);
    }
    assert!(unsafe { kanmli_flush(h.0, 5000) }, "flush during compaction must succeed");
    assert!(dir.join("snapshot.t3u").exists(), "compaction should have created snapshot.t3u");
    let jlen = std::fs::metadata(dir.join("journal.t3j")).map(|m| m.len()).unwrap_or(0);
    assert!(jlen < 256 * 1024, "journal.t3j should have been truncated by compaction (got {jlen})");

    // Subsequent flush must return promptly instead of waiting out its full timeout.
    store.record_confirm("after", "دابا", None);
    let t0 = Instant::now();
    assert!(unsafe { kanmli_flush(h.0, 1000) }, "flush after compaction must return true");
    let elapsed = t0.elapsed();
    assert!(elapsed.as_millis() < 300, "flush after compaction took too long: {elapsed:?}");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn forget_and_flush_in_read_only_dir_do_not_resurrect_word() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        struct RestorePerms(PathBuf, std::fs::Permissions);
        impl Drop for RestorePerms {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, self.1.clone());
            }
        }
        let dir = tempdir("forget-ro-dir");
        let Some(h) = open(Some(&dir)) else { return };
        let stock = top_for(&h, "salam");
        let second = learn_second(&h, "salam");
        assert_ne!(second, stock);
        assert!(unsafe { kanmli_flush(h.0, 1000) });
        let journal = dir.join("journal.t3j");
        assert!(journal.exists(), "journal.t3j should exist before chmod");

        let orig_dir_perms = std::fs::metadata(&dir).unwrap().permissions();
        let _restore = RestorePerms(dir.clone(), orig_dir_perms);
        std::fs::set_permissions(&journal, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();

        unsafe { kanmli_forget(h.0) };
        let flushed = unsafe { kanmli_flush(h.0, 1000) };
        drop(h);

        let h2 = open(Some(&dir)).unwrap();
        let after = top_for(&h2, "salam");
        let recent = s(unsafe { kanmli_recent(h2.0, 5) });
        drop(h2);
        // Durability contract: if flush reports success, the word must stay forgotten across restart.
        if flushed {
            assert_eq!(after, stock, "forget+flush reported success yet forgotten word returned: {after} (recent={recent})");
            assert_eq!(recent, "[]", "forgotten word returned in recent after restart: {recent}");
        }
        // Also verify un-writable journal + read-only dir reports flush failure instead of true.
        let orig_j_perms = std::fs::metadata(&journal).unwrap().permissions();
        let _restore_j = RestorePerms(journal.clone(), orig_j_perms);
        let h3 = open(Some(&dir)).unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o555);
        let _ = learn_second(&h3, "salam");
        assert!(unsafe { kanmli_flush(h3.0, 1000) });
        std::fs::set_permissions(&journal, std::fs::Permissions::from_mode(0o444)).unwrap();
        unsafe { kanmli_forget(h3.0) };
        assert!(
            !unsafe { kanmli_flush(h3.0, 1000) },
            "flush must return false when both dir and journal are read-only"
        );
        drop(h3);
        drop(_restore_j);
        drop(_restore);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn compaction_in_read_only_dir_preserves_journal_and_reports_flush_failure() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        struct RestorePerms(PathBuf, std::fs::Permissions);
        impl Drop for RestorePerms {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, self.1.clone());
            }
        }
        let dir = tempdir("compact-ro-dir");
        let Some(h) = open(Some(&dir)) else { return };
        let store = unsafe { (*h.0).store.as_ref().unwrap() };
        // Fill to exactly 256 KiB (2,048 x 128 B = 262,144 B) so the next record exceeds COMPACT_AT_BYTES.
        for i in 0..2_048u32 {
            store.record_confirm(&format!("k{i}"), "سلام", None);
        }
        assert!(unsafe { kanmli_flush(h.0, 5000) });
        let journal = dir.join("journal.t3j");
        let len_before = std::fs::metadata(&journal).unwrap().len();
        assert_eq!(len_before, 2_048 * 128);

        let orig_dir_perms = std::fs::metadata(&dir).unwrap().permissions();
        let _restore = RestorePerms(dir.clone(), orig_dir_perms);
        std::fs::set_permissions(&journal, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();

        // Next record pushes journal past 256 KiB, triggering compaction against the read-only dir.
        store.record_confirm("trigger", "دابا", None);
        assert!(
            !unsafe { kanmli_flush(h.0, 2000) },
            "flush must report false when compaction fails in a read-only directory"
        );
        let len_after = std::fs::metadata(&journal).unwrap().len();
        assert_eq!(
            len_after,
            len_before + 128,
            "journal.t3j must not be truncated or cleared when compaction fails"
        );
        assert!(!dir.join("snapshot.t3u").exists(), "no partial snapshot should exist");
        drop(h);

        // Reload must still replay all 2,048 entries from the intact journal.
        let h2 = open(Some(&dir)).unwrap();
        assert_eq!(top_for(&h2, "trigger"), "دابا");
        drop(h2);
        drop(_restore);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn score_editing_first_9dim_preserves_second_commit_and_explicit_pick() {
    let dir = tempdir("score-dup-9dim");
    let Some(h) = open(Some(&dir)) else { return };
    // Commit #1: plain Space on `9dim` -> weak first suggestion (`wrong`).
    type_word(&h, "9dim");
    let c1 = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    assert_eq!(field(&c1, "weak"), "true", "{c1}");
    let wrong = field(&c1, "t").to_string();
    assert_ne!(wrong, "قديم");

    // Commit #2: type `9dim` again and explicitly pick `قديم`.
    let j2 = type_word(&h, "9dim");
    let pick_idx = items(&j2)
        .iter()
        .position(|w| w == "قديم")
        .expect("قديم must be in candidate list for 9dim");
    assert!(pick_idx > 0, "precondition: قديم is not rank 0 yet: {j2}");
    let c2 = s(unsafe { kanmli_commit(h.0, pick_idx as u32, KANMLI_PICK) });
    assert_eq!((field(&c2, "t"), field(&c2, "weak")), ("قديم", "false"), "{c2}");

    // Edit commit #1 (in place) from `wrong` to `قديم`.
    assert!(unsafe { kanmli_correct(h.0, cs("9dim").as_ptr(), cs(&wrong).as_ptr(), cs("قديم").as_ptr()) });
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (2, 0, 1, 1),
        "before close: editing first 9dim must preserve second commit and explicit pick: {sc}"
    );
    drop(h);
    let h = open(Some(&dir)).unwrap();
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected")),
        (2, 0, 1, 1),
        "after close: {sc}"
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}
