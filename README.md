# Kanmli

**Kanmli** (كنملي, "I dictate" in Darija) is a Mac keyboard for writing Arabic in Latin letters. Type
Arabizi (`wach 3ndek lwa9t daba`) and get Arabic script (واش عندك الوقت دابا). The most likely word is
already picked, so Space is usually enough. It leans toward Moroccan Darija, with standard Arabic one
shortcut away. It works offline: there is no network code, and what it learns stays on your Mac.

It is a native macOS input method (Swift, InputMethodKit) around the open-source
[Type3arabi](https://github.com/ArabSeven/type3arabi) engine (Rust), with Kanmli's own changes for
Darija, learning from your corrections, and writing profiles you can share. macOS 13 or newer, Apple
silicon and Intel. Windows is planned.

## Install from a release

1. Download `Kanmli-<version>.zip` from the [Releases](https://github.com/marouane53/Kanmli/releases)
   page and double-click it. You get a folder named `Kanmli`.
2. Open Terminal (Applications → Utilities → Terminal), type `bash` and a space, drag `install.sh` from
   the `Kanmli` folder onto the Terminal window, and press Return.

   The script copies `Kanmli.app` to `~/Library/Input Methods` and registers it. Kanmli is not
   notarised by Apple, and macOS refuses to start a downloaded app that is not; the script removes the
   "downloaded from the internet" mark from `Kanmli.app` only.
3. If **Kanmli** is not in the input menu of the menu bar yet: System Settings → Keyboard → Text Input →
   Input Sources → Edit… → **+** → Arabic → **Kanmli** → Add.
4. Choose Kanmli in the input menu (or cycle with the 🌐/fn key or ⌃Space). If typing does nothing, log
   out and back in once.

## Typing

While you type a word, the Latin stays underlined in the text and a list of Arabic words opens under it,
the best one highlighted.

| Key | What it does |
|---|---|
| Space | insert the highlighted word and a space |
| Enter | insert the highlighted word, no space |
| ↓ ↑, Tab, Shift+Tab | highlight another word (↓ past the fifth shows the whole list) |
| Option+1 … Option+9 | insert word 1 … 9 of the list |
| Esc | keep the Latin exactly as typed |
| Shift+Space | keep the Latin as typed, plus a space (for names, French or English words) |
| Backspace | while typing: edit the Latin. Right after a word: the first Backspace removes the space, the second brings the word back with its list, so you can pick another (in apps that allow it) |
| `,` `;` `?` | become `،` `؛` `؟` after an Arabic word |
| digits only | a number stays a number (`2026`) |
| ⌃⇧D | switch between the last two dialects you used |
| click a word | insert it |

**Letters and the digit row.** Kanmli reads every key through your Latin layout, so on French AZERTY the
letters land where the French layout puts them. The Kanmli menu chooses **Letters: French (AZERTY)**,
**US (QWERTY)**, or **follow my last Latin keyboard**. On AZERTY, **Digit row gives 2 3 5 6 7 8 9 without
Shift** (on by default) makes the keys of `é " ( - è _ ç` type the digits Arabizi uses, with Shift for the
characters; the `'` key stays the apostrophe (for `3'`, `7'`).

**Right to left.** An input method cannot change a text field's direction. In Mac apps (TextEdit, Notes,
Mail, Pages), **⌘⌃←** makes the paragraph right-to-left. In browser text fields: right-click → Writing
Direction → Right to Left. The candidate list is drawn right to left.

## Dialects: Darija first

The **Dialect** section of the Kanmli menu (in the input menu, while Kanmli is selected) offers:

- **Darija (Moroccan)**, the default. Moroccan spelling conventions come first: the article where Darija
  writes it (الخدمة for `lkhedma`, but لبن for `lben`; الدار for `ddar`), long vowels
  written out (بارد for `bared`, جار for `jar`), the verbal prefix `ka` as ك (كنبغي for `kanbghi`), the
  feminine `-a` as ة (كاينة for `kayna`), and words typical of Darija ahead of words shared with standard
  Arabic (والو for `walo`, اش for `ach`). Standard Arabic typed in Darija still mostly works.
- **Standard Arabic**: standard spelling first (متى for `mata`, سؤال for `su2al`).
- **Egyptian**, **Levantine**, **Gulf**, **Iraqi**: the engine's model for that dialect, with Kanmli's
  general changes only. Kanmli has not tuned these four, and has no test lists of its own for them (see
  Accuracy).
- **Automatic**: guesses the dialect from the words you commit.

**⌃⇧D** switches between the dialect you use and the one you used before it (Darija ⇄ Standard Arabic
at first; choose Egyptian in the menu and ⌃⇧D switches Egyptian ⇄ Darija). The choice is remembered. The
candidate list shows the dialect at the bottom (دارجة · Darija).

What Kanmli learns from you is filed under the Latin spelling, not the dialect: a word you pick or
correct comes first in every dialect.

## Accuracy

Measured with `scripts/eval.sh` (version 0.4.1, with the default word list): the expected word is the
first choice / among the first three; nothing learned, no context.

| list | Darija | Standard Arabic |
|---|---|---|
| 182 Darija words (`eval/lists/darija-182.tsv`) | **95.1% / 98.9%** | 74.7% / 95.6% |
| 59 standard Arabic words (`eval/lists/standard-arabic-59.tsv`) | 86.4% / 96.6% | **91.5% / 98.3%** |
| 60 Darija words written for tuning (`eval/lists/darija-dev-60.tsv`) | 88.3% / 98.3% ¹ | 66.7% / 93.3% |
| 104 held-out Darija words (not in the repository) | **85.6% / 96.2%** | 65.4% / 87.5% |
| 55 held-out standard Arabic words (not in the repository) | 76.4% / 94.5% | **85.5% / 98.2%** |

The unmodified Type3arabi 1.1.5 engine gives 89.6% / 96.2% on the Darija list (Maghrebi) and 83.1% / 96.6%
on the standard list (standard Arabic). The three lists above were used to tune Kanmli. The two held-out
lists are kept out of the repository so that they stay unseen while the engine is tuned: they only
measure. No answer from any list was copied into the engine's rules.

¹ Three of its spellings (`b3id`, `khawi`, `wlad`) are in the default word list, which is why it rose from
83.3%. The word list covers no spelling of the other four lists.

For Egyptian, Levantine, Gulf and Iraqi the only test rows are upstream's own small sets (41, 87, 18 and
7 rows): Kanmli gives the same results as the unmodified engine there, except Egyptian, which gains
(80.5% first choice against 75.6%). Every step and every miss: [results/accuracy.md](results/accuracy.md).

## What it learns, and how

Kanmli ranks words in layers. From the bottom:

1. **The engine** (Type3arabi's model with Kanmli's changes).
2. **The default word list** that ships with the app (`data/default-words.tsv`): 183 everyday Darija
   words and Moroccan names (first names, family names, cities and countries), each checked by a
   Darija speaker. Words apply in Darija; names in every dialect. For a listed spelling, the listed word
   comes first, also when the dictionary does not have it. A listed word also gets a small lift when
   it is typed with another spelling.
3. **A base writing profile**, if you load one (below).
4. **Your own learning**, which always wins: where you picked, corrected or turned down a word for a
   spelling, the layers under it no longer decide that spelling.

**Your own learning.** Learning is on by default (menu: **Learn from my choices**).

- **Picking a word** (arrows then Space, Option+number, or a click) is remembered: the next time you type
  the same Latin, that word comes first.
- **A plain Space on the first word** counts only as a light vote. It never outweighs a word you picked or
  corrected, and it is dropped if you change the word right after.
- **Fixing the word afterwards** teaches the final word for the Latin you first typed, within two minutes:
  put the caret inside the Arabic word and type the missing letter (while you type one or two Latin
  letters touching an Arabic word, the list offers letters: `i` → ي إ, `t` → ت ط ة, `s` → س ص …), or press
  Backspace twice to reopen the word and pick another, or erase it and type it again. It learns only when
  the final word is Arabic and close to the one it replaced.
- **Recently learned…** lists the last 20 things learned, with a way to remove one. **Forget everything I
  learned…** clears the active learning store. The base, default word list, saved profiles and existing
  backups stay. Kanmli warns you if it cannot confirm the reset on disk.
- **First choice right: 93% of 412 words (last 7 days)** in the menu: how often the first suggestion was
  the word you kept.

**Writing profiles.** Kanmli can save what it learned from you as a writing profile, a small text file
(`My writing.kanmli`) that another copy of Kanmli can use as its base, so it starts out knowing how you
write. **Save my writing…** creates a readable listing next to the profile. If the listing already
exists, Kanmli numbers the new one, even when you replace the profile. The menu also offers
**Use my writing as the base…**, **Load a writing profile…** (as the base, or added to your own learning),
**Remove the base…**. A profile holds only what differs from Kanmli's own suggestions:

- **chosen**: words you picked or corrected for a spelling, including your own words that are not in the
  dictionary;
- **rejected**: words you turned down;
- **latin**: spellings you keep in Latin letters;
- **often**: words you accepted with a plain Space at least 3 times and never changed.

It has no dates, no text from around the cursor, and nothing about where or when you typed. It is plain
text, one entry per line: delete a line to leave that entry out before you share it. Nothing in the base
fades with time. To give someone a copy of Kanmli with your profile as its base, build it from source
with `scripts/package.sh "My writing.kanmli"` (read the listing first: every entry goes to them).

## Privacy

- No network code. Nothing you type leaves your Mac.
- What is stored: pairs of (Latin you typed, Arabic word you chose or accepted), the words you turned
  down, and per-day counts
  (words typed, first suggestion kept, another picked, corrected), in
  `~/Library/Application Support/Kanmli/user/`. The text around the caret is read only to see the word
  you just edited; it is never stored.
- macOS turns input methods off in password fields, so nothing is learned there.
- Before it changes the base, Kanmli copies the folder to `~/Library/Application Support/Kanmli/backups/`
  (the last 10 copies are kept). Settings are in the defaults domain `org.kanmli.inputmethod.Kanmli`.
- A debug log exists for troubleshooting (`defaults write org.kanmli.inputmethod.Kanmli debug -bool
  true`): key codes only, never the characters typed. It is off by default.

## Build from source

Needs macOS 13 or newer, the Xcode command line tools (`xcode-select --install`), and
[rustup](https://rustup.rs) (the Rust version is pinned in `core/rust-toolchain.toml`; rustup installs it).

```bash
git clone https://github.com/marouane53/Kanmli.git
```

```bash
cd Kanmli && scripts/fetch-model.sh
```

```bash
scripts/build.sh
```

```bash
scripts/install.sh
```

- `scripts/fetch-model.sh` downloads the language model (62 MB) into `models/` and checks its SHA-256. It
  is the only download; the model is not in the repository.
- `scripts/build.sh` builds `build/Kanmli.app` for this Mac (`KANMLI_ARCHS="arm64 x86_64"` for both kinds
  of Mac, once `rustup target add x86_64-apple-darwin` is done). It checks the default word list first.
- `scripts/install.sh` copies it to `~/Library/Input Methods`, backs up your learned words first, and
  registers it. `scripts/uninstall.sh` removes it and keeps your learned words (`--purge` deletes them).
- `scripts/test.sh` runs every automated test, off screen: the Rust bridge (learning, layers, dialects,
  profiles, word list), the input method's key handling driven by synthetic key presses on French and
  US layouts, and both kinds of packaged copy started with an empty user folder. To check a copy of
  this Mac's learned data as well, run `KANMLI_CHECK_USER_DATA=1 scripts/test.sh` locally. CI always
  skips personal data.
- `scripts/check-accuracy.sh` compares all 301 public first choices and the first-choice and top-three
  scores in `eval/baseline/` with the shipped defaults enabled. These files reflect commit `f0b9354`.
  Review each changed spelling before updating the baseline for an intentional language change.
- `scripts/eval.sh` measures accuracy. With your own list (one word per line: the Latin, a Tab, the
  Arabic you expect, alternatives separated by `|`), `scripts/eval.sh my-words.tsv` shows the score and
  every miss; `--dialect egyptian` picks a dialect. `scripts/eval.sh --dialects` measures upstream's rows
  for every dialect.
- `scripts/package.sh` builds the release zip (`dist/Kanmli-<version>.zip`: the app, the install script,
  `INSTALL.txt`, the licences). With a profile file, it builds a copy with that profile as its base.

**The default word list.** `data/default-words.tsv`, one row per spelling, four columns separated by tabs:
the Latin as typed, the Arabic (letters and harakat; up to three words, with single spaces), `word` or
`name`, and the dialects it applies to (`MAG` for Darija, `MSA`, `EGY`, `LEV`, `GLF`, `IRQ`, several
separated by commas, or `all`). `scripts/build.sh` checks it and stops at a problem, with its line: a
column missing, a character that is not Arabic, or two rows that give different words for the same
spelling and dialect. A listed word is matched on the whole typed
spelling only: it is not found behind a prefix typed in the same word (`w`, `b`, `l`, `f`, the article).

## Licences and credits

- Kanmli's own code: Apache-2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)).
- The engine: [Type3arabi](https://github.com/ArabSeven/type3arabi) 1.1.5 by Hassan Obaida and the
  Type3arabi contributors, Apache-2.0, in `vendor/type3arabi-1.1.5`. Kanmli changed it; every change is in
  `vendor/patches/kanmli-engine.patch` and explained in [vendor/README.md](vendor/README.md).
- The language model `type3arabi.dat`: Type3arabi's, **CC BY-NC-SA 4.0**, credit Type3arabi. It may be
  used for **non-commercial purposes only**, so Kanmli with the model may not be sold. The datasets it was
  learned from are listed in `vendor/type3arabi-1.1.5/NOTICE.md` and `DATASETS.md`. The licence files
  ship inside the app (`Contents/Resources/Licenses`) and in every release zip.

## Linux (Fcitx5)

An input method for [Fcitx5](https://fcitx-im.org) **5.1.12 or newer**. The automated tests ran on 5.1.24
(Arch, x86-64) and 5.1.25 (Debian, ARM64). It uses the same Rust core and model as the Mac app. The code
is in `linux/`.

**Install.** The script needs `fcitx5`, `cmake`, `make`, a C++ compiler, `curl` and Rust. The package
needs `base-devel` (install it first); `makepkg -s` then installs `cmake`, `git` and `cargo` (from `rust`
or `rustup`).

```sh
linux/scripts/install.sh --enable      # build, install with sudo, add Kanmli to Fcitx5, restart it
# or, as an Arch package:
cd linux/pkg && makepkg -si           # then restart Fcitx5 (see below)
```

The script puts the addon in the addon folder of Fcitx5 (`/usr/lib/fcitx5` on Arch), the model in `/usr/share/kanmli`, and `kanmli-ctl` in
`/usr/bin`. With the package, add **Kanmli** yourself in `fcitx5-configtool`. Switch input methods with
the key you set in Fcitx5 (often Ctrl+Space). Restart Fcitx5 after a package install:
`systemctl --user restart omarchy-fcitx5.service` on Omarchy, else `fcitx5 -d -r`.

**Typing.** The keys are the ones in [Typing](#typing), with these changes: **Alt+1 … Alt+5** pick word
1 … 5 of the page (not Option), and **Ctrl+Shift+D** switches between the last two dialects. Backspace
twice (bring a word back) and letter mode (edit a word in place) work **only in apps that give Fcitx5 the
text around the cursor** (most GTK and Qt apps; some terminals and Electron apps do not). Where they
do not, the rest works without it.
AZERTY: the number row types `2 3 5 6 7 8 9` without Shift, like the Mac app, and Shift gives the other
character of the key (`é " ( - è _ ç` on a French layout). On another layout where Shift gives the digits,
such as Belgian, Shift gives the French character until you have typed the key once without Shift.

**Settings.** `fcitx5-configtool` → Input Method → Kanmli → configure: **Dialect**, **Learn the words
you choose**, **AZERTY keyboards: the number row types digits**, and the debug switch (writes the kind of each key, never the letters, to
`~/.local/share/kanmli/kanmli.log`). Your learned words are in `~/.local/share/kanmli`.

**`kanmli-ctl`** looks after that data:

```sh
kanmli-ctl recent 20          # the last 20 learned words
kanmli-ctl score 30           # how often the first choice was right, last 30 days
kanmli-ctl export words.t3learn  # save your learned words (import FILE brings them back)
kanmli-ctl forget salam سلام    # forget one learned word (without WORD: the kept Latin text)
kanmli-ctl forget-all
```

The commands that change data refuse to run while Fcitx5 runs; stop it first, or use `--force`.

**Remove.** (If `install.sh` put the files there first, run the uninstall before `makepkg -si`.)

```sh
linux/scripts/uninstall.sh --profile   # files (script installs) and the Fcitx5 entry; --purge also deletes your data
sudo pacman -Rns kanmli-fcitx5-git     # if you installed the package; then run the line above
                                       # with --profile to take Kanmli out of Fcitx5
```

**Known limits on Linux.** There is no Mac menu: settings live in Fcitx5. Letters you delete or change in the app yourself, outside Kanmli's own editing, are not learned.

## Windows

Planned: a Windows build of Kanmli from the engine's Windows keyboard.

## Known limits

1. **Prefixes and suffixes the model has not seen** (`ma…ch`, `gha-`, `-k`, `-ha`, `-hom`), and `l` +
   article before a moon letter (`llkhedma` = للخدمة). Words of the default list and words you taught
   Kanmli are matched on the whole spelling you type: typed with a prefix in the same word (`w`, `b`,
   `l`, `f`, the article), they come only if the engine finds them by itself.
2. **Long `i` in Darija** (`9dim` = قديم, `twil` = طويل): a general rule costs standard Arabic typed in
   Darija, so it is left out. Correct the word once and it is remembered.
3. **`s` `t` `d` for ص ط ض.** Moroccan Arabizi often writes `sber` for صبر, `ta9a` for طاقة. That needs
   context or retraining, not a blunt rule.
4. **The Maghrebi data mixes in other varieties:** `salam` gives سالم first and سلام second.
5. **Spelling habits** (learning a spelling convention from your corrections and applying it to new
   words) are built and tested but switched off: they gained at most one word in 91 in a simulation.
6. **Egyptian, Levantine, Gulf and Iraqi** are not tuned, and measured only on upstream's small sets.
7. **Picked or corrected?** A writing profile says "chosen" for both: they are recorded the same way.
8. **Not notarised by Apple**, so a release needs the install script (or the quarantine mark removed by
   hand).
9. **Intel Macs**: the release runs on them, but has been tried under Rosetta only, not on an Intel Mac.
