# Kanmli accuracy

Measured with `scripts/eval.sh` (`build/rust/release/kanmli-eval`), offline, with the model
`models/type3arabi.dat` (SHA-256 ee62d19a…a9bb). Each cell: the expected word is the first choice /
among the first three. No context, nothing learned, diacritics ignored, any listed spelling counts (as
upstream's `t3a-cli eval`). The default word list is used as the app uses it: empty in version 0.4.0,
183 reviewed rows from version 0.4.1.

Dialects: **Darija** = 0.80 Maghrebi + 0.15 standard Arabic (+ 0.0125 each other dialect);
**Standard Arabic** = 0.95 standard Arabic; Egyptian, Levantine, Gulf and Iraqi = 0.80 on that dialect
+ 0.15 standard Arabic, like Darija.

## The lists

| list | rows | what it is | used for |
|---|---|---|---|
| `eval/lists/darija-182.tsv` | 182 | everyday Moroccan Darija words | tuning and measuring |
| `eval/lists/standard-arabic-59.tsv` | 59 | everyday standard Arabic words | tuning and measuring |
| `eval/lists/darija-dev-60.tsv` | 60 | Darija words written for tuning: long vowels, short `e`, words that start with ل, article words (11 spellings overlap `darija-182.tsv`) | tuning |
| two held-out lists (Darija, standard Arabic) | | kept out of the repository so that they stay unseen while the engine is tuned | measuring only |

Nothing from a list was copied into rules, phrases or shortcuts: the engine changes below are spelling
conventions, and every one was checked against all the lists at once.

## Version 0.4.1: the default word list

`data/default-words.tsv` now holds 183 rows (105 Darija words, 78 names), each reviewed by a Darija
speaker. Every one of them comes first when typed (183 of 183 in Darija; the 78 names also in Standard
Arabic); without the list, 2 of them did.

| list | Darija | Standard Arabic |
|---|---|---|
| darija-182 | 95.1% / 98.9% (same) | 74.7% / 95.6% (`tanja` طنجة now 3rd) |
| standard-arabic-59 | 86.4% / 96.6% (same) | 91.5% / 98.3% (same) |
| darija-dev-60 | 88.3% / 98.3% (was 83.3%: `b3id`, `khawi`, `wlad` are listed) | 66.7% / 93.3% (same) |
| held-out Darija (104) | 85.6% / 96.2% (was 87.5%: `ddraham` now gives دراهم 3rd instead of الدراهم) ¹ | 65.4% / 87.5% (same) |
| held-out standard Arabic (55) | 76.4% / 94.5% (same) | 85.5% / 98.2% (same) |

¹ Verify the exact pre-0.4.1 held-out baseline locally: the held-out list is not in this repository (the earlier note read "was 97.1%").

A listed word also gets a small lift under other spellings (the list is recorded like a learned
choice), which is what moved `tanja` up and `ddraham`'s article form down.

After the engine fixes in this audit (`gemination_rules` scoped to non-overridden dialects so Darija
doubled sun-letter article rules no longer leak into MSA, `distinct_prior` separated from bigram PMI
and decoupled from hamza ordering), target-dialect scores are unchanged (`darija-182` Darija
`95.1% / 98.9%`, `standard-arabic-59` Standard `91.5% / 98.3%`, `darija-dev-60` Darija
`88.3% / 98.3%`, and all `scripts/eval.sh --dialects` rows identical). Only Darija lists typed under
Standard Arabic moved slightly (`darija-182` Standard `74.2% / 95.1%`, `darija-dev-60` Standard
`66.7% / 88.3%`), because doubled sun letters now read as plain gemination in Standard Arabic.

## Version 0.4.0

| list | Darija | Standard Arabic |
|---|---|---|
| darija-182 | **95.1% / 98.9%** | 74.7% / 95.1% |
| standard-arabic-59 | 86.4% / 96.6% | **91.5% / 98.3%** |
| darija-dev-60 | **83.3% / 98.3%** | 66.7% / 93.3% |

The Darija list typed in Standard Arabic (and the reverse) is not a target; it is shown to keep an eye
on it. These are the numbers of version 0.3 too: no ranking rule changed in 0.3 or 0.4.

### The other dialects

Kanmli does not tune Egyptian, Levantine, Gulf or Iraqi. The only test rows for them are upstream's own
(`vendor/type3arabi-1.1.5/data/eval/smoke.tsv` and `everyday.tsv`, rows marked with that dialect), which
upstream used while building its engine, so they flatter it; and they are few. `scripts/eval.sh
--dialects` measures them. Upstream = the unmodified 1.1.5 engine (`t3a-cli eval --dialect`).

| rows | n | upstream 1.1.5 | Kanmli 0.4.0 |
|---|---|---|---|
| Egyptian, in Egyptian | 41 | 75.6% / 95.1% | 80.5% / 97.6% |
| Levantine, in Levantine | 87 | 74.7% / 88.5% | 74.7% / 88.5% |
| Gulf, in Gulf | 18 | 94.4% / 100% | 94.4% / 100% |
| Iraqi, in Iraqi | 7 | 85.7% / 85.7% | 85.7% / 85.7% |
| Maghrebi, in Darija | 20 | 80.0% / 95.0% | 90.0% / 100% |
| standard Arabic, in Standard Arabic | 20 | 80.0% / 100% | 90.0% / 95.0% (−5.0% in first 3) |

Kanmli's general changes (below) cost these dialects nothing on these rows except one MSA row in
the first 3 (`95.0%` vs `100%`). The Egyptian gain comes from the dialect-distinct prior (step 4):
with it off (`--params "distinct_bonus = 0"`) Egyptian is back at 75.6% / 95.1%. (Note: in
`kanmli-engine.patch`, hamza-on-alef dialect ordering was previously coupled to `distinct_bonus > 0`
and has now been decoupled.)

The 200 rows marked for every dialect, first choice / first three: Darija 81.5% / 96.5%, Standard
Arabic 82.5% / 95.5%, Egyptian 88.0% / 97.0%, Levantine 86.5% / 97.5%, Gulf 88.5% / 97.5%, Iraqi 85.0% /
97.0%, Automatic 89.0% / 97.5%.

## How the engine changes were chosen

Every change is in `vendor/patches/kanmli-engine.patch` and described in `vendor/README.md`.

| step | change | darija-182, Darija | standard-59, Darija | standard-59, Standard | darija-dev-60, Darija | darija-182, Standard |
|---|---|---|---|---|---|---|
| 0 | upstream 1.1.5 unmodified | 89.6% / 96.2% | 86.4% / 94.9% | 83.1% / 96.6% | | 74.7% / 95.1% |
| 1 | overrides: Maghrebi article `l`→ال, doubled sun letter = article, `l`+article = لل; standard final `a` | 90.7% / 98.4% | 86.4% / 98.3% | 86.4% / 98.3% | | 69.8% / 92.3% |
| 2 | override rows also replace generic gemination; standard final `a` rebalanced (ة ى before nothing) | 90.7% / 98.4% | 86.4% / 96.6% | 88.1% / 98.3% | | 73.6% / 94.0% |
| 3 | doubled first letter: article ~2:1 over a plain doubled consonant | 91.8% / 98.4% | 86.4% / 96.6% | 88.1% / 98.3% | | 74.2% / 93.4% |
| – | tried: more Maghrebi weight in Darija (0.86–0.95): +1 Darija, −1 standard; not kept | | | | | |
| 4 | dialect-distinct prior `distinct_bonus = 0.25` (swept 0.15–0.7; ≥0.35 costs standard Arabic) | 92.9% / 98.4% | 86.4% / 96.6% | 88.1% / 98.3% | | 74.2% / 93.4% |
| 5 | medial hamza seat from the neighbouring vowel (`u2`→ؤ, `2u`→ؤو, `i2`/`2i`→ئ) | 92.9% / 98.4% | 86.4% / 96.6% | 91.5% / 98.3% | | 74.2% / 93.4% |
| 6 | Darija: hamza-on-alef spelling chosen by Darija frequency (اش, اجي) | 94.0% / 98.4% | 86.4% / 96.6% | 91.5% / 98.3% | 75.0% / 96.7% | 74.2% / 93.4% |
| 7a | override hook made exact (other dialects keep the compiled rules) | 92.3% / 97.8% | 84.7% / 96.6% | 91.5% / 98.3% | 73.3% / 98.3% | 74.2% / 95.1% |
| 7b | + Maghrebi final `-a`: ة 0.37 next to ا 0.55 | 94.5% / 98.9% | 86.4% / 96.6% | 91.5% / 98.3% | 75.0% / 96.7% | 74.7% / 95.1% |
| 8 | + long vowels: medial `a` → ا 0.60, `u` → و 0.50; prefix `ka` → ك | 95.1% / 98.9% | 86.4% / 96.6% | 91.5% / 98.3% | 80.0% / 96.7% | 74.7% / 95.1% |
| 9 | + article `l`: ال and ل equal (was 0.70 / 0.30) | **95.1% / 98.9%** | **86.4% / 96.6%** | **91.5% / 98.3%** | **83.3% / 98.3%** | 74.7% / 95.1% |

Step 7a was a bug fix: the first override hook gave overridden chunks the converted rule table for every
dialect, and part of the Darija gain of steps 1–6 came from that side effect on final `-a`. Step 7b
states it as a convention.

Long-vowel sweep (first choice; darija-182 / standard-59 in Darija / standard-59 in Standard /
darija-dev-60):

| rows tried | without the `ka` prefix rule | with the `ka` prefix rule |
|---|---|---|
| none | 94.5 / 86.4 / 91.5 / 75.0 | 94.5 / 86.4 / 91.5 / 75.0 |
| `a` 0.55 | 93.4 / 84.7 / 91.5 / 78.3 | |
| `a` 0.60 | 93.4 / 84.7 / 91.5 / 80.0 | 95.6 / 84.7 / 91.5 / 80.0 |
| `a` 0.65 | 94.0 / 83.1 / 91.5 / 83.3 | 96.2 / 83.1 / 91.5 / 83.3 |
| `a` 0.80, `i` 0.88, `u` 0.70, `o` 0.75 (first attempt) | 89.0 / 67.8 / 91.5 / 86.7 | |
| `i` 0.70 / 0.80 / 0.85 | 94.5 / 83.1 · 93.4 / 78.0 · 93.4 / 76.3 | |
| `u` 0.50 | 94.0 / 88.1 / 91.5 / 75.0 | |
| `o` 0.65 | 93.4 / 86.4 / 91.5 / 75.0 | |
| `a` 0.60, `u` 0.50 | 92.9 / 86.4 / 91.5 / 80.0 | **95.1 / 86.4 / 91.5 / 80.0 (kept)** |
| `a` 0.65, `u` 0.50 or 0.60 | | 95.6 / 84.7 / 91.5 / 83.3 |
| `a` 0.75, `u` 0.50 | | 95.1 / 83.1 / 91.5 / 85.0 |
| `a` 0.65, `i` 0.70, `u` 0.50 | | 95.1 / 81.4 / 91.5 / 83.3 |

Kept: the strongest setting that costs standard Arabic nothing in either dialect. Stronger `a`, or any
`i` rule, gains Darija words but costs standard words typed in Darija (`marhaban`, `hadhihi`, `3amal`
are typed with short vowels). Standard Arabic is not affected by any of these Maghrebi rows.

Article weight on word-initial `l` (with step 8): 0.70 → darija-dev-60 80.0% (`lben` البين, `lsan`
السن); 0.60 → 81.7% (`lben`); 0.55 → 81.7%; 0.50 → 83.3%. The other lists did not move.

### Spelling habits: measured, shipped off

`core/examples/habits_sim.rs`: a simulated user types one half of darija-182 (Space on right words, picks
or corrections on wrong ones), then first choice is measured on the other half and on standard Arabic
(engine of step 6). Result (half A trains / half B trains):

| habit weight (β max, k) | other half, Darija | standard, in Darija | standard, in Standard |
|---|---|---|---|
| 0.3, 1 | 88 → 88 / 83 → 84 (of 91) | 51 → 51 / 51 → 50 | 54 → 55 / 54 → 54 |
| 0.3, 3 | 88 → 88 / 83 → 84 | 51 → 51 / 51 → 51 | 54 → 54 / 54 → 55 |
| 0.5, 1 | 88 → 88 / 83 → 83 | 51 → 52 / 51 → 52 | 54 → 54 / 54 → 53 |
| 0.8, 1 | 88 → 87 / 83 → 80 | 51 → 51 / 51 → 52 | 54 → 52 / 54 → 54 |

At most one word of 91 gained, and losses as soon as the weight grows: it ships switched off
(`HABIT_BETA_MAX = 0`). The remaining misses are about which word, not about spelling habits.

## Remaining misses (0.4.0)

- darija-182 in Darija (9): `salam` سالم (سلام 2nd), `hamdullah` حمدلله, `bsa7a` بساحة (بصحة 2nd),
  `lwalida` الواليدة, `goulti` جولتي (قولتي 2nd), `sber` سبر (صبر 2nd), `sift` سيفت, `ta9a` تقا (طاقة
  3rd), `lma` لما (الما 2nd).
- standard-59 in Standard Arabic (5): `ana` أن, `ila` إلا, `aljami3a` الجمعة, `tab3an` تبعا, `7ukuma` حكما.
- darija-dev-60 in Darija (10): long `i` (`9dim` قدم, `twil` طوال, `b3id` بعد, `mrid` مريد), `khawi` خوي,
  `wlad` ولد, `dreb` درب, `lqa` لقا, `l7em` لحم, `lddar` الدار.

Most need ص/ط for `s`/`t`, a long `i`, or a greeting phrase; fixing them one by one would be fitting the
lists. A reviewed default word list (`data/default-words.tsv`) is the place for everyday words the engine
misses. When it fills up, `kanmli-profile check-words data/default-words.tsv --against eval/lists/*.tsv`
counts the rows of each list whose spelling the word list covers: those rows then measure the list, not
the engine.
