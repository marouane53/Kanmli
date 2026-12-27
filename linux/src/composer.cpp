#include "composer.h"

#include <algorithm>
#include <fcitx-utils/keysym.h>
#include <fcitx-utils/utf8.h>

namespace kanmli {

using namespace fcitx;

static_assert(static_cast<int>(Dialect::Darija) == KANMLI_DARIJA && static_cast<int>(Dialect::Standard) == KANMLI_STANDARD &&
                  static_cast<int>(Dialect::Automatic) == KANMLI_AUTO && static_cast<int>(Dialect::Egyptian) == KANMLI_EGYPTIAN &&
                  static_cast<int>(Dialect::Levantine) == KANMLI_LEVANTINE && static_cast<int>(Dialect::Gulf) == KANMLI_GULF &&
                  static_cast<int>(Dialect::Iraqi) == KANMLI_IRAQI,
              "Dialect must match core/include/kanmli.h");

namespace {

// Alt, Ctrl, Super and Shift: the modifiers that change what a key means here.
const KeyStates kModifiers{KeyState::Alt, KeyState::Ctrl, KeyState::Super, KeyState::Shift};

// A Latin letter or a digit starts a word. U+00D7 and U+00F7 are not letters.
bool isWordStart(char32_t c) {
    return (c < 0x250 && ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= 0xC0 && c != 0xD7 && c != 0xF7))) ||
           (c >= '0' && c <= '9');
}

// Arabic letters (and the marks and tatweel that sit on them): what a word is made of.
bool isArabicLetter(char32_t c) {
    return (c >= 0x0621 && c <= 0x064A) || (c >= 0x064B && c <= 0x0652) || (c >= 0x0671 && c <= 0x06D3) || c == 0x0640;
}

// Letters and digits of other scripts count, but not the punctuation and symbol blocks (dashes, euro, arrows).
bool isLetterOrDigit(char32_t c) {
    // The Arabic block holds punctuation too (، ؛ ؟): only its letters and digits count.
    if (c >= 0x0600 && c <= 0x06FF) return isArabicLetter(c) || (c >= 0x0660 && c <= 0x0669) || (c >= 0x06F0 && c <= 0x06F9);
    if (c >= 0x1F000) return false;   // emoji
    bool symbol = (c >= 0x2000 && c <= 0x2BFF) || (c >= 0x3000 && c <= 0x303F);
    return isWordStart(c) || (c >= 0x250 && !symbol);
}

bool isControl(char32_t c) { return c < 0x20 || c == 0x7f; }


bool startsArabic(const std::optional<std::string> &text) {
    if (!text || text->empty()) return false;
    return isArabicLetter(*utf8::MakeUTF8CharRange(*text).begin());
}

bool hasArabic(const std::string &text) {
    for (char32_t c : utf8::MakeUTF8CharRange(text)) {
        if (isArabicLetter(c)) return true;
    }
    return false;
}

bool hasOnlyArabic(const std::string &w) {
    for (char32_t c : utf8::MakeUTF8CharRange(w)) {
        if (!isArabicLetter(c)) return false;
    }
    return !w.empty();
}

bool isModifierKey(const Key &key) {
    KeySym sym = key.sym();
    return key.isModifier() || sym == FcitxKey_Caps_Lock || sym == FcitxKey_Num_Lock || sym == FcitxKey_Scroll_Lock ||
           sym == FcitxKey_ISO_Level3_Shift || sym == FcitxKey_Mode_switch;
}

bool isDialectSwitch(const Key &key) {
    KeyStates mods = key.states() & kModifiers;
    return mods == KeyStates{KeyState::Ctrl, KeyState::Shift} && (key.sym() == FcitxKey_d || key.sym() == FcitxKey_D);
}

}  // namespace

Composer::Composer(Core &core, const Settings &settings) : core_(core), settings_(settings) {
    core_.setDialect(static_cast<unsigned>(settings_.dialect));
    core_.setLearning(settings_.learning);
}

void *Composer::forget(bool keepHistory) {
    void *old = context_;
    // A reset by the app (the caret moved) does not end an edit: it is learned at the next word.
    if (!keepHistory) {
        finalize();
        core_.settle();
        history_.clear();
    }
    core_.reset();
    core_.clearContext();
    clearState();
    context_ = nullptr;
    lastArabic_ = false;
    anchor_.reset();
    reopened_.reset();
    erased_.reset();
    joinerAfter_ = false;
    return old;
}

// What is remembered about the text before the caret belongs to one context.
void Composer::dropMemory() {
    finalize();
    core_.settle();
    core_.clearContext();
    history_.clear();
    anchor_.reset();
    reopened_.reset();
    erased_.reset();
    joinerAfter_ = false;
    lastArabic_ = false;
}

bool Composer::key(TextClient &client, const Key &key, int code, std::optional<KeyStates> raw) {
    rawStates_ = raw.value_or(key.states());
    // What the number row types without Shift, for charOf.
    if (code >= 10 && code <= 19 && !rawStates_.testAny(kModifiers | KeyStates{KeyState::Mod5, KeyState::CapsLock})) {
        unshifted_[static_cast<size_t>(code - 10)] = Key::keySymToUnicode(key.sym());
    }
    if (client.id() != lastContext_) {
        if (lastContext_ && !composing()) dropMemory();
        lastContext_ = client.id();
    }
    if (isDialectSwitch(key)) {
        switchDialect(client);
        return true;
    }
    return composing() ? handleComposing(client, key, code) : handleIdle(client, key, code);
}

// The key positions of the number row (X keycodes: 1 2 3 4 5 6 7 8 9 0).
char32_t Composer::charOf(const Key &key, int code) const {
    char32_t c = Key::keySymToUnicode(key.sym());
    if (!settings_.azertyDigits || code < 10 || code > 19) return c;
    const char32_t digit = U"1234567890"[code - 10];
    const KeyStates held = rawStates_ & (kModifiers | KeyStates{KeyState::Mod5});
    // Shift gives the digit on AZERTY. The key gives it without Shift here, so Shift gives the other
    // character (é " ( - è _ ç), which would be out of reach. 1, 4 and 0 are not changed.
    // Fcitx5 does not tell the keymap of the desktop: the character is the one the key typed before, and
    // the French one until then.
    if (held == KeyStates{KeyState::Shift} && c == digit && digit != '1' && digit != '4' && digit != '0') {
        const char32_t seen = unshifted_[static_cast<size_t>(code - 10)];
        return seen != 0 && seen != digit ? seen : U"&é\"'(-è_çà"[code - 10];
    }
    // Shift, AltGr, Alt, Ctrl: the character of the layout as it is.
    if (held.toInteger() != 0) return c;
    if (c == digit) return c;   // QWERTY: nothing to do
    bool inNumber = composing() && !list_.raw.empty() &&
                    std::all_of(list_.raw.begin(), list_.raw.end(), [](char ch) { return ch >= '0' && ch <= '9'; });
    switch (digit) {
    case '1':
    case '0':
        return inNumber ? digit : c;   // & and à stay, except inside a number
    case '4':   // the apostrophe (3', 7') stays, except inside a number of two or more digits or after other digits
        return inNumber && (list_.raw.size() >= 2 || (list_.raw.back() != '3' && list_.raw.back() != '7')) ? digit : c;
    default:
        return digit;
    }
}

bool Composer::handleIdle(TextClient &client, const Key &key, int code) {
    // A modifier or a lock key alone changes nothing.
    if (isModifierKey(key)) return false;
    KeyStates mods = key.states() & kModifiers;
    const KeySym sym = key.sym();
    // Shortcuts (Ctrl+A, Alt+Tab ...) belong to the app.
    if (mods.testAny(KeyStates{KeyState::Alt, KeyState::Ctrl, KeyState::Super})) {
        anchor_.reset();
        joinerAfter_ = false;
        return false;
    }
    if (sym == FcitxKey_BackSpace) {
        if (anchor_ && anchor_->trailingSpace) {   // the first Backspace after a word: the app deletes the space
            anchor_->trailingSpace = false;
            return false;
        }
        bool reopened = reopenAfterBackspace(client);
        if (!reopened) {
            noteHostEdit(client, true);
        }
        joinerAfter_ = false;
        return reopened;
    }
    anchor_.reset();
    if (sym == FcitxKey_Delete) noteHostEdit(client, false);
    const bool afterJoiner = joinerAfter_;
    joinerAfter_ = false;
    char32_t c = charOf(key, code);
    if (c == 0 || isControl(c) || sym == FcitxKey_space) {
        return false;
    }
    if (isWordStart(c)) {
        std::optional<int> touching = touchingArabic(client, afterJoiner);
        CandidateList l = core_.push(c);
        if (l.accepted && !l.empty()) {
            letterMode_ = touching.has_value();
            letterPos_ = touching.value_or(1);
            show(client, l);
            return true;
        }
    }
    // Not the start of a word. After an Arabic word, , ; ? are Arabic punctuation; all else is the app's.
    if (lastArabic_ && (c == ',' || c == ';' || c == '?')) {
        client.commit(utf8::UCS4ToUTF8(arabicPunct(c)));
        return true;
    }
    if (isLetterOrDigit(c)) lastArabic_ = false;
    // The AZERTY rule changed the character: the app would type the one of the layout.
    if (c != Key::keySymToUnicode(sym)) {
        client.commit(utf8::UCS4ToUTF8(c));
        return true;
    }
    return false;
}

bool Composer::handleComposing(TextClient &client, const Key &key, int code) {
    KeyStates mods = key.states() & kModifiers;
    const KeySym sym = key.sym();

    // A modifier press alone is never a shortcut. Lock keys and AltGr are not in Fcitx5's isModifier().
    if (isModifierKey(key)) return false;
    syncPage(client);

    // Alt+1 ... Alt+5: choose a candidate of the page. Other Alt+digits are the app's. The digit is the
    // key position when it is known (AZERTY gives other characters there).
    int digit = (code >= 10 && code <= 18) ? code - 10 : (sym >= FcitxKey_1 && sym <= FcitxKey_9 ? sym - FcitxKey_1 : -1);
    if (mods == KeyStates{KeyState::Alt} && digit >= 0) {
        int n = digit;
        int first = selected_ < static_cast<int>(list_.choices()) ? selected_ / kPageSize * kPageSize : 0;
        if (n < kPageSize && first + n < static_cast<int>(list_.choices())) {
            selected_ = first + n;
            commit(client, KANMLI_PICK);
            return true;
        }
    }
    // Shortcuts: keep the word, then the app has the key.
    if (mods.testAny(KeyStates{KeyState::Alt, KeyState::Ctrl, KeyState::Super})) {
        commit(client, KANMLI_ENTER);
        anchor_.reset();
        joinerAfter_ = false;
        return false;
    }

    switch (sym) {
    case FcitxKey_space:
        commit(client, mods.test(KeyState::Shift) ? KANMLI_RAW_SPACE : (navigated_ ? KANMLI_PICK : KANMLI_SPACE));
        return true;
    case FcitxKey_Return:
    case FcitxKey_KP_Enter:
        commit(client, KANMLI_ENTER);
        return true;
    case FcitxKey_Escape:
        commit(client, KANMLI_RAW);
        return true;
    case FcitxKey_BackSpace: {
        CandidateList l = core_.pop();
        if (l.empty()) {
            letterMode_ = false;
            if (reopened_) {   // a reopened word erased: wait for its retyped spelling
                erased_ = Recent{reopened_->key, reopened_->word, now()};
                reopened_.reset();
            }
            clear(client);
        } else {
            show(client, l);
        }
        return true;
    }
    case FcitxKey_Down:
        move(client, 1);
        return true;
    case FcitxKey_Up:
        move(client, -1);
        return true;
    case FcitxKey_Tab:   // Fcitx5 gives Shift+Tab as Tab with Shift
    case FcitxKey_ISO_Left_Tab:
        move(client, (sym == FcitxKey_ISO_Left_Tab || mods.test(KeyState::Shift)) ? -1 : 1);
        return true;
    case FcitxKey_Page_Down:
        move(client, kPageSize);
        return true;
    case FcitxKey_Page_Up:
        move(client, -kPageSize);
        return true;
    case FcitxKey_Left:
    case FcitxKey_Right:
    case FcitxKey_Home:
    case FcitxKey_End:
    case FcitxKey_Delete:
        commit(client, KANMLI_ENTER);
        anchor_.reset();
        joinerAfter_ = false;
        return false;
    default:
        break;
    }

    char32_t c = charOf(key, code);
    if (c == 0 || isControl(c)) {         // F1, Insert ...: keep the word, the app has the key
        commit(client, KANMLI_ENTER);
        anchor_.reset();
        joinerAfter_ = false;
        return false;
    }
    CandidateList l = core_.push(c);
    if (l.accepted && !l.empty()) {
        show(client, l);
        return true;
    }
    // Not part of a word (punctuation, symbol): keep the highlighted word, then the character.
    bool before = lastArabic_;
    CommitResult r = commit(client, KANMLI_PUNCT);
    bool arabic = r.arabic || (r.kind == "Number" && before);
    client.commit(utf8::UCS4ToUTF8(arabic ? arabicPunct(c) : c));
    lastArabic_ = arabic;
    joinerAfter_ = false;
    return true;
}

// The item to commit: the highlighted choice, or the raw Latin when that is what is kept.
int Composer::chosenIndex() const {
    if (selected_ < static_cast<int>(list_.choices())) return list_.choiceIndex[static_cast<size_t>(selected_)];
    for (size_t i = 0; i < list_.items.size(); i++) {
        if (list_.items[i].kind == "RawLatin") return static_cast<int>(i);
    }
    return 0;
}

// The core puts the raw Latin first once the user has kept it for this word: then no choice of the list
// is highlighted (`selected_` is past the choices) and Space or Enter keep the Latin.
int Composer::firstSelection() const {
    bool latin = !list_.items.empty() && list_.items[0].kind == "RawLatin";
    return latin ? static_cast<int>(list_.choices()) : 0;
}

CommitResult Composer::commit(TextClient &client, unsigned how) {
    if (letterMode_) return commitLetter(client, how);
    bool before = lastArabic_;
    CommitResult r = core_.commit(chosenIndex(), how);
    client.commit(r.text + (r.space ? " " : ""));
    lastArabic_ = r.arabic || (r.kind == "Number" && before);
    if (r.kind == "Joiner" || how == KANMLI_PUNCT || r.text.empty()) {
        anchor_.reset();
    } else {
        anchor_ = Anchor{r.key, r.latin, r.text, r.rank, r.space, r.kind == "RawLatin"};
    }
    clear(client);
    noteCommit(r);
    return r;
}

// Letter mode: insert the chosen letter (or the Latin with Esc), no space, nothing learned as a word.
CommitResult Composer::commitLetter(TextClient &client, unsigned how) {
    std::string raw = list_.raw, text;
    if (how == KANMLI_RAW) {
        text = raw;
    } else if (how == KANMLI_RAW_SPACE) {
        text = raw + " ";
    } else {
        text = selected_ < static_cast<int>(list_.choices()) ? list_.choice(static_cast<size_t>(selected_)).text
                                                              : (list_.items.empty() ? raw : list_.items.front().text);
    }
    core_.reset();
    noteLetter(client, how == KANMLI_RAW_SPACE ? raw : text);
    reopened_.reset();
    erased_.reset();
    client.commit(text);
    clear(client);
    letterMode_ = false;
    anchor_.reset();
    CommitResult r;
    r.text = text;
    r.latin = raw;
    r.kind = "Letter";
    r.arabic = hasArabic(text);
    return r;
}

// After a word commit: learn a correction if this word replaced the one that was reopened.
void Composer::noteCommit(const CommitResult &r) {
    auto wasReopened = reopened_, wasErased = erased_;
    reopened_.reset();
    erased_.reset();
    joinerAfter_ = r.kind == "Joiner";
    // Route a: the reopened word was chosen again, or another one.
    if (wasReopened && r.arabic && r.text != wasReopened->word) core_.correct(wasReopened->key, wasReopened->word, r.text);
    // Route c: a reopened word was erased and a new spelling typed in its place.
    if (wasErased && r.arabic && now() - wasErased->time <= kWindow) core_.correct(wasErased->key, wasErased->word, r.text);
    finalize();
    if (r.arabic && !r.key.empty()) history_.push_back({r.key, r.text, r.text, now(), std::nullopt});
    prune();
}

void Composer::finalize() {
    for (Written &w : history_) {
        if (w.word == w.original || !w.editedAt) continue;
        if (!hasOnlyArabic(w.word)) continue;   // a Latin letter inside the word teaches nothing
        if (*w.editedAt - w.time <= kWindow) core_.correct(w.key, w.original, w.word);
        w.original = w.word;
    }
}

void Composer::prune() {
    auto t = now();
    history_.erase(std::remove_if(history_.begin(), history_.end(), [&](const Written &w) { return t - w.time > kWindow; }),
                   history_.end());
    if (history_.size() > kHistorySize) history_.erase(history_.begin(), history_.end() - kHistorySize);
}

// The token around the caret, Latin letters and digits included, so an edit that leaves Latin inside an
// Arabic word is seen as such (and not learned). nullopt: the app does not tell its text.
std::optional<std::pair<std::string, std::string>> Composer::tokenAround(TextClient &client) const {
    auto inWord = [](char32_t c) { return isArabicLetter(c) || isLetterOrDigit(c); };
    auto before = client.textBefore(40), after = client.textAfter(40);
    if (!before || !after) return std::nullopt;
    std::u32string b, a;
    for (char32_t c : utf8::MakeUTF8CharRange(*before)) b.push_back(c);
    for (char32_t c : utf8::MakeUTF8CharRange(*after)) a.push_back(c);
    size_t from = b.size();
    while (from > 0 && inWord(b[from - 1])) from--;
    size_t to = 0;
    while (to < a.size() && inWord(a[to])) to++;
    std::string left, right;
    for (size_t i = from; i < b.size(); i++) left += utf8::UCS4ToUTF8(b[i]);
    for (size_t i = 0; i < to; i++) right += utf8::UCS4ToUTF8(a[i]);
    return std::make_pair(left, right);
}

// The app is about to delete next to the caret: an edited recent word there is no longer what was noted.
void Composer::noteHostEdit(TextClient &client, bool backward) {
    auto token = tokenAround(client);
    // The character to delete must be inside the word (not the space after it).
    if (!token || (backward ? token->first.empty() : token->second.empty())) return;
    std::string word = token->first + token->second;
    for (Written &w : history_) {
        if (w.editedAt && w.word == word) {
            w.word = w.original;
            w.editedAt.reset();
        }
    }
}

void Composer::noteLetter(TextClient &client, const std::string &letter) {
    auto token = tokenAround(client);
    if (!token) return;
    std::string left = token->first, right = token->second;
    // An app that shows the preedit inline may report it as part of the text: it is not the word's.
    const std::string raw = list_.raw;
    if (!raw.empty() && left.size() >= raw.size() && left.compare(left.size() - raw.size(), raw.size(), raw) == 0) {
        left.erase(left.size() - raw.size());
    } else if (!raw.empty() && right.compare(0, raw.size(), raw) == 0) {
        right.erase(0, raw.size());
    }
    if (left.empty() && right.empty()) return;
    std::string oldWord = left + right, newWord = left + letter + right;
    // Only Arabic letters in an Arabic word: a Latin letter inside it teaches nothing.
    auto arabicOnly = hasOnlyArabic;
    if (!arabicOnly(oldWord)) return;   // Latin was left inside before: nothing to learn from this word
    for (size_t i = history_.size(); i-- > 0;) {
        Written &w = history_[i];
        if (w.word == oldWord && now() - w.time <= kWindow) {
            w.word = newWord;
            w.editedAt = now();
            return;
        }
    }
}

bool Composer::reopenAfterBackspace(TextClient &client) {
    if (!anchor_) return false;
    Anchor a = *anchor_;
    anchor_.reset();
    size_t n = 0;
    for (char32_t c : utf8::MakeUTF8CharRange(a.word)) {
        (void)c;
        n++;
    }
    std::optional<std::string> before = client.textBefore(n);
    if (!before || *before != a.word) return false;
    CandidateList l = core_.reopen(a.latin, a.rank);
    if (l.empty()) {
        core_.reset();
        return false;
    }
    if (!client.deleteBefore(n)) {
        core_.reset();
        return false;
    }
    // The word is open again: its weak vote is cancelled, and what replaces it is a correction.
    core_.cancelWeak(a.key, a.word);
    reopened_ = Recent{a.key, a.word, now()};
    for (size_t i = history_.size(); i-- > 0;) {
        if (history_[i].word == a.word) {
            history_.erase(history_.begin() + static_cast<std::ptrdiff_t>(i));
            break;
        }
    }
    letterMode_ = false;
    show(client, l);
    // The word that was committed is highlighted. It is found by its text: learning may have moved it
    // since, so its old rank can be another word now. (When it was the raw Latin one, nothing in the
    // list is highlighted and Space or Enter keep the Latin.)
    int item = l.sel;
    for (size_t i = 0; i < l.items.size(); i++) {
        if (l.items[i].text == a.word && (l.items[i].kind == "RawLatin") == a.raw) {
            item = static_cast<int>(i);
            break;
        }
    }
    selected_ = static_cast<int>(l.choiceIndex.size());
    for (size_t i = 0; i < l.choiceIndex.size(); i++) {
        if (l.choiceIndex[i] == item) selected_ = static_cast<int>(i);
    }
    showNow(client);
    return true;
}

std::optional<int> Composer::touchingArabic(TextClient &client, bool afterJoiner) const {
    if (afterJoiner) return std::nullopt;
    std::optional<std::string> before = client.textBefore(1), after = client.textAfter(1);
    // The one character before the caret is its last one: textBefore(1) gives exactly that.
    bool b = startsArabic(before), a = startsArabic(after);
    if (b && a) return 1;
    if (a) return 0;
    if (b) return 2;
    return std::nullopt;
}

void Composer::pick(TextClient &client, int index) {
    if (!composing() || client.id() != context_ || index < 0 || index >= static_cast<int>(list_.choices())) return;
    selected_ = index;
    commit(client, KANMLI_PICK);
}

void Composer::keepWord(TextClient &client) {
    if (!composing() || client.id() != context_) return;
    commit(client, KANMLI_ENTER);
    forget();
}

void Composer::redraw(TextClient &client) {
    if (composing() && client.id() == context_) {
        showNow(client);
    } else {
        client.hide();
    }
}

void Composer::show(TextClient &client, const CandidateList &list) {
    list_ = list;
    if (letterMode_ && utf8::lengthValidated(list_.raw) > 2) letterMode_ = false;
    if (letterMode_) rebuildLetters();
    context_ = client.id();
    selected_ = firstSelection();   // `navigated_` stays: it is for the whole word, as in Composer.swift
    showNow(client);
}

// Letters for the Latin characters, then the Latin itself.
void Composer::rebuildLetters() {
    const std::string raw = list_.raw;
    list_.items.clear();
    list_.choiceIndex.clear();
    for (const std::string &t : core_.letters(raw, letterPos_)) {
        list_.choiceIndex.push_back(static_cast<int>(list_.items.size()));
        list_.items.push_back({t, "Letter"});
    }
    list_.items.push_back({raw, "RawLatin"});
}

void Composer::showNow(TextClient &client) {
    client.show(list_, selected_, dialectFooter(settings_.dialect, list_.dialect));
}

void Composer::clearState() {
    letterMode_ = false;
    list_ = CandidateList{};
    selected_ = 0;
    navigated_ = false;
}

void Composer::clear(TextClient &client) {
    clearState();
    context_ = nullptr;
    client.hide();
}

// The user may have turned the page with the mouse: the selection moves to the first word of that page.
void Composer::syncPage(TextClient &client) {
    int page = client.shownPage();
    // `selected_` past the choices (the raw Latin) is shown on the first page.
    int current = selected_ < static_cast<int>(list_.choices()) ? selected_ / kPageSize : 0;
    if (page >= 0 && page != current && page * kPageSize < static_cast<int>(list_.choices())) {
        selected_ = page * kPageSize;
    }
}

void Composer::move(TextClient &client, int delta) {
    int n = static_cast<int>(list_.choices());
    if (n == 0) return;
    navigated_ = true;
    if (selected_ >= n) {   // the raw Latin is highlighted: leave it
        selected_ = delta < 0 ? std::max(0, n + delta) : std::min(delta - 1, n - 1);
    } else if (delta == 1 || delta == -1) {
        selected_ = (selected_ + delta + n) % n;   // wrap
    } else {
        selected_ = std::min(std::max(0, selected_ + delta), n - 1);
    }
    showNow(client);
}

void Composer::setDialect(Dialect d) {
    if (d == settings_.dialect) return;
    settings_.previous = settings_.dialect;
    settings_.dialect = d;
    core_.setDialect(static_cast<unsigned>(d));
    if (changed_) changed_(settings_);
}

void Composer::switchDialect(TextClient &client) {
    setDialect(settings_.other());
    if (composing()) {
        if (!letterMode_) list_ = core_.current();   // the letters do not depend on the dialect
        selected_ = firstSelection();
        showNow(client);
    } else {
        client.toast(std::string(dialectArabic(settings_.dialect)) + " · " + dialectLabel(settings_.dialect));
    }
}

bool Composer::configure(const Settings &settings) {
    bool dialectChanged = settings.dialect != settings_.dialect;
    settings_ = settings;
    core_.setLearning(settings_.learning);
    if (!dialectChanged) return false;
    // The core forgets what Automatic has learned when the dialect is set: only for a real change.
    core_.setDialect(static_cast<unsigned>(settings_.dialect));
    if (!composing()) return false;
    if (!letterMode_) list_ = core_.current();
    selected_ = firstSelection();
    return true;
}

}  // namespace kanmli
