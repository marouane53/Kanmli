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

// Letters and digits of other scripts count, but not the punctuation and symbol blocks (dashes, euro, arrows).
bool isLetterOrDigit(char32_t c) {
    bool symbol = (c >= 0x2000 && c <= 0x2BFF) || (c >= 0x3000 && c <= 0x303F);
    return isWordStart(c) || (c >= 0x250 && !symbol);
}

bool isControl(char32_t c) { return c < 0x20 || c == 0x7f; }

bool isDialectSwitch(const Key &key) {
    KeyStates mods = key.states() & kModifiers;
    return mods == KeyStates{KeyState::Ctrl, KeyState::Shift} && (key.sym() == FcitxKey_d || key.sym() == FcitxKey_D);
}

}  // namespace

Composer::Composer(Core &core, const Settings &settings) : core_(core), settings_(settings) {
    core_.setDialect(static_cast<unsigned>(settings_.dialect));
    core_.setLearning(settings_.learning);
}

void *Composer::forget() {
    void *old = context_;
    core_.reset();
    core_.clearContext();
    clearState();
    context_ = nullptr;
    lastArabic_ = false;
    return old;
}

bool Composer::key(TextClient &client, const Key &key) {
    if (isDialectSwitch(key)) {
        switchDialect(client);
        return true;
    }
    return composing() ? handleComposing(client, key) : handleIdle(client, key);
}

bool Composer::handleIdle(TextClient &client, const Key &key) {
    KeyStates mods = key.states() & kModifiers;
    // Shortcuts (Ctrl+A, Alt+Tab ...) belong to the app.
    if (mods.testAny(KeyStates{KeyState::Alt, KeyState::Ctrl, KeyState::Super})) return false;
    char32_t c = Key::keySymToUnicode(key.sym());
    if (c == 0 || isControl(c) || key.sym() == FcitxKey_space) return false;
    if (isWordStart(c)) {
        CandidateList l = core_.push(c);
        if (l.accepted && !l.empty()) {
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
    return false;
}

bool Composer::handleComposing(TextClient &client, const Key &key) {
    KeyStates mods = key.states() & kModifiers;
    const KeySym sym = key.sym();

    // A modifier press alone is never a shortcut. Lock keys and AltGr are not in Fcitx5's isModifier().
    if (key.isModifier() || sym == FcitxKey_Caps_Lock || sym == FcitxKey_Num_Lock ||
        sym == FcitxKey_Scroll_Lock || sym == FcitxKey_ISO_Level3_Shift || sym == FcitxKey_Mode_switch)
        return false;
    syncPage(client);

    // Alt+1 ... Alt+5: choose a candidate of the page. Other Alt+digits are the app's.
    if (mods == KeyStates{KeyState::Alt} && sym >= FcitxKey_1 && sym <= FcitxKey_9) {
        int n = sym - FcitxKey_1;
        int first = selected_ / kPageSize * kPageSize;
        if (n < kPageSize && first + n < static_cast<int>(list_.choices())) {
            selected_ = first + n;
            commit(client, KANMLI_PICK);
            return true;
        }
    }
    // Shortcuts: keep the word, then the app has the key.
    if (mods.testAny(KeyStates{KeyState::Alt, KeyState::Ctrl, KeyState::Super})) {
        commit(client, KANMLI_ENTER);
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
        return false;
    default:
        break;
    }

    char32_t c = Key::keySymToUnicode(sym);
    if (c == 0 || isControl(c)) {         // F1, Insert ...: keep the word, the app has the key
        commit(client, KANMLI_ENTER);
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
    return true;
}

CommitResult Composer::commit(TextClient &client, unsigned how) {
    bool before = lastArabic_;
    int index = selected_ < static_cast<int>(list_.choices()) ? list_.choiceIndex[static_cast<size_t>(selected_)] : 0;
    CommitResult r = core_.commit(index, how);
    client.commit(r.text + (r.space ? " " : ""));
    lastArabic_ = r.arabic || (r.kind == "Number" && before);
    clear(client);
    return r;
}

void Composer::pick(TextClient &client, int index) {
    if (!composing() || client.id() != context_ || index < 0 || index >= static_cast<int>(list_.choices())) return;
    selected_ = index;
    commit(client, KANMLI_PICK);
}

void Composer::keepWord(TextClient &client) {
    if (!composing() || client.id() != context_) return;
    commit(client, KANMLI_PICK);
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
    context_ = client.id();
    selected_ = 0;   // `navigated_` stays: it is for the whole word, as in Composer.swift
    showNow(client);
}

void Composer::showNow(TextClient &client) {
    client.show(list_, selected_, dialectFooter(settings_.dialect, list_.dialect));
}

void Composer::clearState() {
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
    if (page >= 0 && page != selected_ / kPageSize && page * kPageSize < static_cast<int>(list_.choices())) {
        selected_ = page * kPageSize;
    }
}

void Composer::move(TextClient &client, int delta) {
    int n = static_cast<int>(list_.choices());
    if (n == 0) return;
    navigated_ = true;
    if (delta == 1 || delta == -1) {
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
        list_ = core_.current();
        selected_ = 0;
        showNow(client);
    } else {
        client.toast(std::string(dialectArabic(settings_.dialect)) + " · " + dialectLabel(settings_.dialect));
    }
}

void Composer::configure(const Settings &settings) {
    settings_ = settings;
    core_.setDialect(static_cast<unsigned>(settings_.dialect));
    core_.setLearning(settings_.learning);
    if (composing()) {
        list_ = core_.current();
        selected_ = 0;
    }
}

}  // namespace kanmli
