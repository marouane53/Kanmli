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
fn a_learned_latin_choice_still_commits_latin_without_scoring_an_arabic_word() {
    let dir = tempdir("latin-first");
    let Some(h) = open(Some(&dir)) else { return };
    type_word(&h, "salam");
    unsafe { kanmli_commit(h.0, 0, KANMLI_RAW) };
    drop(h);
    let h = open(Some(&dir)).unwrap();
    for how in [KANMLI_RAW, KANMLI_RAW_SPACE, KANMLI_SPACE] {
        assert_eq!(items(&type_word(&h, "salam"))[0], "salam");
        let c = s(unsafe { kanmli_commit(h.0, 0, how) });
        assert_eq!(field(&c, "t"), "salam");
        assert_eq!(field(&c, "kind"), "RawLatin");
        assert_eq!(field(&c, "weak"), "false");
        assert_eq!(field(&c, "space"), if how == KANMLI_RAW { "false" } else { "true" });
    }
    unsafe { kanmli_settle(h.0) };
    let score = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!(num(&score, "committed"), 0);
    assert_eq!(num(&score, "kept"), 0);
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
fn flush_tracks_our_writer_through_compaction_and_skipped_records() {
    let dir = tempdir("receipts");
    let Some(h) = open(Some(&dir)) else { return };
    for i in 0..1100 {
        assert!(unsafe { kanmli_correct(h.0, cs(&format!("w{i}")).as_ptr(), cs("برد").as_ptr(), cs("بارد").as_ptr()) });
    }
    assert!(unsafe { kanmli_flush(h.0, 10000) });
    assert!(dir.join("snapshot.t3u").is_file());
    assert!(unsafe { kanmli_flush(h.0, 500) });
    type_word(&h, "abcdefghijklmnopqrstuvwxyzabcdefghijk");
    unsafe { kanmli_commit(h.0, 0, KANMLI_RAW) };
    assert!(unsafe { kanmli_flush(h.0, 500) });
    drop(h);
    let h = open(Some(&dir)).unwrap();
    assert!(s(unsafe { kanmli_recent(h.0, 5) }).contains("بارد"));
}

#[test]
fn failed_journal_writes_block_flush_and_export() {
    let dir = tempdir("append-error");
    let Some(h) = open(Some(&dir)) else { return };
    std::fs::create_dir(dir.join("journal.t3j")).unwrap();
    learn_second(&h, "salam");
    assert!(!unsafe { kanmli_flush(h.0, 1000) });
    let dest = dir.join("out.t3learn");
    assert!(!unsafe { kanmli_export(h.0, cs(dest.to_str().unwrap()).as_ptr()) });
    assert!(!dest.exists());
    std::fs::remove_dir(dir.join("journal.t3j")).unwrap();
    unsafe { kanmli_forget(h.0) };
    assert!(unsafe { kanmli_flush(h.0, 1000) });
}

#[test]
fn forget_reaches_an_already_open_handle_on_focus_and_in_the_menu() {
    let dir = tempdir("two-handles");
    let Some(a) = open(Some(&dir)) else { return };
    let second = learn_second(&a, "salam");
    assert!(unsafe { kanmli_flush(a.0, 2000) });
    let b = open(Some(&dir)).unwrap();
    let c = open(Some(&dir)).unwrap();
    assert_eq!(top_for(&b, "salam"), second);
    unsafe { kanmli_forget(a.0) };
    assert!(unsafe { kanmli_flush(a.0, 2000) });
    unsafe { kanmli_clear_context(b.0) };
    assert_ne!(top_for(&b, "salam"), second);
    assert_eq!(s(unsafe { kanmli_recent(c.0, 5) }), "[]");
    let fresh = open(Some(&dir)).unwrap();
    assert_eq!(s(unsafe { kanmli_recent(fresh.0, 5) }), "[]");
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
    bytes
        .chunks_exact(t3a_engine::journal::RECORD_SIZE)
        .filter_map(|c| {
            let mut b = [0u8; 128];
            b.copy_from_slice(c);
            t3a_engine::journal::JournalRecord::from_bytes(&b)
        })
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

/// When typing ends in a text field no correction can follow, so the votes still waiting are
/// written then. A process that is killed never closes its session.
#[test]
fn weak_votes_are_written_when_typing_ends() {
    let dir = tempdir("settle");
    let Some(h) = open(Some(&dir)) else { return };
    let top = top_for(&h, "salam");
    type_word(&h, "salam");
    unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) };
    unsafe { kanmli_settle(h.0) };
    assert!(unsafe { kanmli_flush(h.0, 2000) });
    assert_eq!(journal_kinds(&dir), vec![(7, "salam".to_string(), top)], "written before any close");
    let sc = s(unsafe { kanmli_score(h.0, 7) });
    assert_eq!((field(&sc, "committed"), field(&sc, "kept")), ("1", "1"), "{sc}");
    unsafe { kanmli_settle(std::ptr::null_mut()) };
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

/// Backspace right after a word opens it again. Chosen again, it is still one word typed: it used to
/// count twice, which lowered "First choice right".
#[test]
fn a_word_reopened_and_chosen_again_counts_once() {
    let (root, dir) = nested("score-reopen");
    let Some(h) = open(Some(&dir)) else { return };
    let score = |h: &H| {
        let sc = s(unsafe { kanmli_score(h.0, 7) });
        (num(&sc, "committed"), num(&sc, "kept"), num(&sc, "picked"), num(&sc, "corrected"))
    };
    type_word(&h, "salam");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_PICK) }); // the first suggestion, picked
    assert_eq!(score(&h), (1, 1, 0, 0));
    assert!(unsafe { kanmli_flush(h.0, 2000) }); // the count is in the file already
    let latin = cs(field(&c, "latin"));
    unsafe { kanmli_reopen(h.0, latin.as_ptr(), 0) };
    assert_eq!(score(&h), (0, 0, 0, 0), "an open word is not a typed word yet");
    unsafe { kanmli_commit(h.0, 1, KANMLI_SPACE) }; // another suggestion this time
    assert_eq!(score(&h), (1, 0, 1, 0));
    // A plain Space, reopened and kept: one word, kept once its vote settles.
    type_word(&h, "daba");
    let c = s(unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) });
    let (key, word, latin) = (cs(field(&c, "key")), cs(field(&c, "t")), cs(field(&c, "latin")));
    unsafe { kanmli_reopen(h.0, latin.as_ptr(), 0) };
    assert!(unsafe { kanmli_cancel_weak(h.0, key.as_ptr(), word.as_ptr()) }); // as the input method does
    unsafe { kanmli_commit(h.0, 0, KANMLI_SPACE) };
    // Reopening another spelling than the last word's takes nothing back.
    unsafe { kanmli_reopen(h.0, cs("bghit").as_ptr(), 0) };
    unsafe { kanmli_reset(h.0) };
    drop(h);
    let h = open(Some(&dir)).unwrap();
    assert_eq!(score(&h), (2, 1, 1, 0));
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
