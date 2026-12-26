# Vendored code and model

## type3arabi-1.1.5/

Source tree of [Type3arabi](https://github.com/ArabSeven/type3arabi) v1.1.5 (tag `v1.1.5`),
copied on 2026-12-10 from the release source archive without its `target/` build folder.
Code licence: Apache-2.0 (`type3arabi-1.1.5/LICENSE`, `NOTICE.md`, `COPYRIGHT.md`).
Only `crates/t3a-engine` and `crates/t3a-data` are built for Kanmli on macOS (`crates/t3a-cli` is
upstream's command-line tool, handy for comparing with the unmodified engine). The Windows crates
(`t3a-tip`, `t3a-ui`, `t3a-hotkey`, `t3a-paths`) are kept for a Windows build of Kanmli.
The other files (upstream's documentation, website, installer and data tools) are kept as released.
This copy is the source of truth for Kanmli: it does not follow upstream automatically.

## ../models/type3arabi.dat

The language model, 62,095,040 bytes. It is not in the repository: `scripts/fetch-model.sh` downloads it
and checks this hash.

    SHA-256 ee62d19aba4c64818ff0bbabcc7d2db9a3abcd8bb629da4fba5982de8a47a9bb

Extracted from the release installer `Type3arabi-1.1.5-x64.msi`
(SHA-256 `ce71f3f6e87e4b2373e5ca8dd954e6e90429c04acc100be69d6450a6f3b31fbc`, as published with the
GitHub release). The model hash equals the `sha256` in `type3arabi-1.1.5/data/model.lock.toml`
(`data_version = 2026120301`, upstream URL
`https://github.com/ArabSeven/type3arabi/releases/download/model-2026120301/type3arabi.dat`).

Model licence: **CC BY-NC-SA 4.0** (see `type3arabi-1.1.5/COPYRIGHT.md` and `DATASETS.md`).
Non-commercial use only: Kanmli with this model may not be sold.

## Kanmli's changes to the vendored engine

All changes are in one patch, `patches/kanmli-engine.patch` (a unified diff against the unmodified
1.1.5 tree, `a/` = upstream, `b/` = this folder). Apply it to a fresh upstream copy with
`patch -p1 < ../patches/kanmli-engine.patch` from inside the upstream tree. Upstream's own engine tests
still pass (`cargo test -p t3a-engine -p t3a-data` in `type3arabi-1.1.5`: 94 passed, including 2 new for
`align.rs` and 2 for the learned layers). Measurements for each step: `../results/accuracy.md`.

1. **Rule overrides** (`data/seed/overrides.tsv`, new; `seed.rs` `with_overrides` / `apply_overrides` /
   `has_override` / `override_covers`). Upstream's trained rules replace the hand-written seed chunk by
   chunk, so a spelling convention could not be corrected without retraining. Override rows replace,
   for their chunk, positions and dialects only, what would otherwise apply. The lexicon search
   (`search.rs` `overridden_rules`) keeps the compiled rules for the dialects the overrides do not cover
   (weighted by their share of π) and adds the override rows for the dialects they cover, so the standard Arabic
   profile scores exactly as without Maghrebi overrides. (A first version replaced the whole chunk by the
   converted table for every dialect; that was not exact and was fixed on 2026-12-11.) Override rows also
   replace the generic doubled-consonant reading of their chunk (`search.rs`, `oov.rs`). The rows
   (conventions, not words):
   - Maghrebi word-initial `l`: ال and ل equal (0.50 / 0.50; upstream ل 0.60). Word frequencies decide:
     الخدمة over لخدمة, but لبن over البين.
   - Maghrebi word-initial doubled sun letter (`tt dd rr zz ss nn chch`) reads as the article
     (ddar = الدار), about 2:1 over a plain doubled consonant.
   - Maghrebi `l` + doubled sun letter (`ltt ldd lrr lzz lss lnn`) reads as لل (lddar = للدار).
   - Maghrebi word-final `a`: ا 0.55, ة 0.37 (the feminine: kayna = كاينة), ى 0.04, ه 0.03, nothing 0.01.
   - Maghrebi medial `a` → ا 0.60 (nothing 0.38) and `u` → و 0.50: long vowels in Moroccan Arabizi
     (bared = بارد, jar = جار). Kept moderate, and not applied to `i`: stronger weights cost standard
     Arabic typed in the Darija profile (sweep in `../results/accuracy.md`).
   - Maghrebi verbal prefix `ka` at the start: ك 0.85 (kanbghi = كنبغي, kat3ref = كتعرف), كا 0.15.
   - MSA word-final `a`: ا 0.42, ة 0.22, ى 0.16, nothing 0.12, ه 0.08 (upstream: ا 0.54, nothing 0.02).
   - All dialects: medial hamza seat from the neighbouring vowel (`u2` ؤ, `2u` ؤو, `i2`/`2i` ئ).
2. **Dialect-distinct prior** (`params.rs` `distinct_bonus` 0.25 and `distinct_cap` 3.0, `search.rs`
   `distinct_prior`). In a fixed profile, a lexicon word gains
   `0.25 · clamp(lp[profile dialect] − max lp[other dialects], 0, 3)` in its LM term, so words typical of
   Darija (والو) beat words shared with MSA. Set `distinct_bonus = 0` to get upstream's scoring back.
3. **Hamza-on-alef spelling in dialect profiles** (`search.rs`, before `order_hamza_variants`). When MSA
   has π < 0.5 (Darija and the other dialects), the spelling variant of a word that differs only in أ/إ/آ/ا is chosen
   by the profile's own frequencies (اش, اجي), not by MSA frequency as upstream does. The standard Arabic profile
   keeps upstream's rule.
4. **Learning model** (`journal.rs`, `user.rs`, `store.rs`, `learning_file.rs`), for learning from the
   final word:
   - new journal kinds 7 WEAK (a plain Space on the top word: a small score bonus, `WEAK_WEIGHT` 0.25 of a
     choice, never sticky), 8 CONFIRM (an explicit pick or a correction, applied like CHOOSE) and
     9 FORGET (forget one choice and that key's negative evidence);
   - negative evidence cancels the weak votes of that word; `forget`, `recent`, `choice_pairs`,
     `rejected` on `MemoryUser` and `UserStore`; `record_weak` / `record_confirm` / `forget` writers;
   - snapshot v2 (`0x54335502`) adds the weak votes; v1 snapshots still load;
   - `UserStore::open_with(.., legacy_weak)`: journals written by Kanmli 0.1 are read with this rule:
     a CHOOSE record followed by the NEGATIVE of the same key in the same second was an explicit pick;
     any other CHOOSE was a plain Space and becomes a weak vote. Upstream's `open` keeps the old meaning,
     so upstream's tests are unchanged in substance (one test now also accepts CONFIRM records);
   - export and import carry the new kinds (`journal::is_learning_kind`).
5. **Aligner and spelling habits** (`align.rs`, new; `shortcuts.rs` carries `Habits`; `oov.rs` /
   `search.rs` blend them into the rule scores). `align` reads a Latin word as a given Arabic word
   through the engine's rules; `disagreements` keeps the spans where the user's word differs from the
   word they rejected; `Habits::blend` mixes personal counts into a chunk's rules, at most `beta_max`.
   Kanmli ships it with `beta_max = 0` (off): see `core/src/learn.rs` and `../results/accuracy.md`.
6. **Base layer for writing profiles** (`user.rs` `Layered`, `store.rs` `set_base` / `has_base` /
   `with_model` / `record_negative`). A saved way of writing (`core/src/profile.rs`) is loaded as a second
   `MemoryUser` under the personal one. Personal learning wins key by key: where the user picked, corrected
   or rejected something, the base is ignored for that spelling; elsewhere the two add up and the base's
   preferred word comes first unless the user rejected it. The base is kept in memory only: never written
   to the journal or the snapshot, so a wipe, a compaction or an eviction of the personal model leaves it
   as it is.
7. **Default word list as a third layer** (`store.rs` `set_defaults` / `has_defaults`; `user.rs`
   `Layered` now takes any number of layers, top first). The list shipped with the app
   (`core/src/words.rs`, `../data/default-words.tsv`) is a `MemoryUser` under the base. The rule of item 6
   holds layer by layer: the first layer with a pick, a correction or a rejection for a spelling decides
   it, the layers above it add up, and the first layer with a choice puts its word first unless a layer
   above rejected it. With two layers this is exactly item 6. Kept in memory only, like the base. Read access for profiles: `is_empty`, `has_choice`, `has_explicit`, `negative_count`,
   `choices_by_key`, `negatives`, `weak_votes`. (Upstream declares `user_half_life_days = 90` in
   `params.rs` but no code applies it: nothing learned decays, personal or base.)
8. **Security, robustness and correctness fixes** (`store.rs`, `user.rs`, `search.rs`, `oov.rs`,
   `params.rs`, `charlm.rs`, `learning_file.rs`, `t3a-data/src/lib.rs`):
   - `store.rs`: explicit `WriterCmd::{Record, Wipe, Flush(SyncSender<bool>)}` channel with a joined
     writer handle on `Drop` (replacing `sent`/file-size polling so dropped or compacted records never
     hang `flush`); `Wipe` deletes `snapshot.t3u` and `journal.t3j` under the lock, falls back to a
     durable `KIND_WIPE` tombstone if the directory is read-only while `journal.t3j` is writable, and
     reports write/wipe durability errors through `flush()`; ownership-checked `LockFile` tokens;
     unique `create_new` temp files in `replace_file`; bounded `own` offsets (4096); single-pass
     `compact_with`; `export()` replays `MemoryUser::to_records`; `import()` upgrades `KIND_CHOOSE`
     to `KIND_CONFIRM` when `legacy_weak`.
   - `user.rs`: `strip_marks(word).len() <= 84` and `saturating_add(1)` in record methods; zero-alloc
     fast paths when `weak`/`neg` are empty; `Layered::sticky` breaks on `has_explicit(key)` (matching
     `Layered::usr`); `evict()` handles `max_keys == 0`, rebuilds `words`, and deterministically caps
     `choices`, `weak`, and `neg` at exact `max_keys` even on equal weights/timestamps.
   - `search.rs` & `oov.rs`: `distinct_prior` uses `dialect::argmax(pi)`; `chunk_rules` scales `q_any`
     by `sum(pi)` and clamps `arabic_len <= 3`; `order_hamza_variants` skips groups with differing
     user scores and decouples from `distinct_bonus > 0`; `distinct_prior` is added outside `lm` so
     bigram PMI is not cancelled; bounds checks on `nodes`/`words` and saturating arithmetic. (Generic
     gemination stays suppressed on overridden chunks to preserve v0.4.1 Standard-mode scoring on
     Darija doubled sun-letter words.)
   - `params.rs`, `charlm.rs`, `learning_file.rs`, `t3a-data/src/lib.rs`: finite/bounded TOML params,
     empty-slot guard in `CharLm::new`, checked arithmetic and control/bidi rejection in
     `learning_file::decode`, checked arithmetic and `is_file()` check in `t3a-data`.
