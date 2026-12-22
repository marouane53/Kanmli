#include "engine.h"

#include <fcitx-utils/keysym.h>
#include <fcitx-utils/log.h>
#include <fcitx-utils/utf8.h>
#include <fcitx/candidatelist.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputpanel.h>

namespace kanmli {

using namespace fcitx;

namespace {

constexpr int kPageSize = 5;   // candidates shown at once

// Alt, Ctrl, Super and Shift: the modifiers that change what a key means here.
const KeyStates kModifiers{KeyState::Alt, KeyState::Ctrl, KeyState::Super, KeyState::Shift};

// The word list shows the choices, not the raw Latin item that the core puts last.
class Candidate : public CandidateWord {
public:
    Candidate(KanmliEngine *engine, int index, const std::string &text)
        : CandidateWord(Text(text)), engine_(engine), index_(index) {}
    void select(InputContext *ic) const override { engine_->pick(ic, index_); }

private:
    KanmliEngine *engine_;
    int index_;
};

// A letter below U+0250 or a digit starts a word.
bool isWordStart(char32_t c) {
    return (c < 0x250 && ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= 0xC0 && c != 0xD7 && c != 0xF7))) || (c >= '0' && c <= '9');
}

// Letters and digits of other scripts count, but not the punctuation and symbol blocks (dashes, euro, arrows).
bool isLetterOrDigit(char32_t c) {
    bool symbol = (c >= 0x2000 && c <= 0x2BFF) || (c >= 0x3000 && c <= 0x303F);
    return isWordStart(c) || (c >= 0x250 && !symbol);
}

bool isControl(char32_t c) { return c < 0x20 || c == 0x7f; }

}  // namespace

KanmliEngine::KanmliEngine(Instance *instance, const Paths &paths)
    : instance_(instance), core_(std::make_unique<Core>(paths)) {
    if (!core_->ok()) {
        FCITX_ERROR() << "Kanmli: cannot open the model " << paths.model << ". Keys pass through.";
    }
}

void KanmliEngine::forget() {
    core_->reset();
    core_->clearContext();
    clear(nullptr);
    ic_ = nullptr;
    lastArabic_ = false;
}

void KanmliEngine::activate(const InputMethodEntry &, InputContextEvent &) { forget(); }

void KanmliEngine::deactivate(const InputMethodEntry &, InputContextEvent &event) {
    InputContext *ic = event.inputContext();
    // The user switched to another input method: keep the highlighted word, as Composer.swift does.
    if (event.type() == EventType::InputContextSwitchInputMethod && ic == ic_ && composing()) {
        commit(ic, KANMLI_PICK);
        forget();
        return;
    }
    // On focus-out Fcitx5 (or the app) has already committed the Latin text as typed, as it does for
    // all input methods that use a preedit. Committing the Arabic word too would add it after the
    // Latin text, so the word is dropped.
    bool mine = ic == ic_;
    forget();
    if (mine) updateUI(ic);
}

void KanmliEngine::reset(const InputMethodEntry &, InputContextEvent &) {
    // The app moved the caret or cleared the field: the word is not wanted there.
    InputContext *old = ic_;
    // Also when idle: the Arabic-punctuation state and the core context belong to the old caret place.
    forget();
    if (old) updateUI(old);
}

void KanmliEngine::keyEvent(const InputMethodEntry &, KeyEvent &event) {
    if (event.isRelease() || !core_->ok()) return;
    InputContext *ic = event.inputContext();
    // A word started in another context is not this one's.
    if (composing() && ic != ic_) {
        InputContext *old = ic_;
        forget();
        updateUI(old);
    }
    bool used = composing() ? handleComposing(ic, event.key()) : handleIdle(ic, event.key());
    if (used) event.filterAndAccept();
}

bool KanmliEngine::handleIdle(InputContext *ic, const Key &key) {
    KeyStates mods = key.states() & kModifiers;
    // Shortcuts (Ctrl+A, Alt+Tab ...) belong to the app.
    if (mods.testAny(KeyStates{KeyState::Alt, KeyState::Ctrl, KeyState::Super})) return false;
    char32_t c = Key::keySymToUnicode(key.sym());
    if (c == 0 || isControl(c) || key.sym() == FcitxKey_space) return false;
    if (isWordStart(c)) {
        CandidateList l = core_->push(c);
        if (l.accepted && !l.empty()) {
            show(ic, l);
            return true;
        }
    }
    // Not the start of a word. After an Arabic word, , ; ? are Arabic punctuation; all else is the app's.
    if (lastArabic_ && (c == ',' || c == ';' || c == '?')) {
        ic->commitString(utf8::UCS4ToUTF8(arabicPunct(c)));
        return true;
    }
    if (isLetterOrDigit(c)) lastArabic_ = false;
    return false;
}

bool KanmliEngine::handleComposing(InputContext *ic, const Key &key) {
    KeyStates mods = key.states() & kModifiers;
    const KeySym sym = key.sym();

    // A modifier press alone is never a shortcut. Lock keys and AltGr are not in Fcitx5's isModifier().
    if (key.isModifier() || sym == FcitxKey_Caps_Lock || sym == FcitxKey_Num_Lock ||
        sym == FcitxKey_Scroll_Lock || sym == FcitxKey_ISO_Level3_Shift || sym == FcitxKey_Mode_switch)
        return false;
    syncPage(ic);

    // Alt+1 ... Alt+5: choose a candidate of the page. Other Alt+digits are the app's.
    if (mods == KeyStates{KeyState::Alt} && sym >= FcitxKey_1 && sym <= FcitxKey_9) {
        int n = sym - FcitxKey_1;
        int first = selected_ / kPageSize * kPageSize;
        if (n < kPageSize && first + n < static_cast<int>(list_.choices())) {
            selected_ = first + n;
            commit(ic, KANMLI_PICK);
            return true;
        }
    }
    // Shortcuts: keep the word, then the app has the key.
    if (mods.testAny(KeyStates{KeyState::Alt, KeyState::Ctrl, KeyState::Super})) {
        commit(ic, KANMLI_ENTER);
        return false;
    }

    switch (sym) {
    case FcitxKey_space:
        commit(ic, mods.test(KeyState::Shift) ? KANMLI_RAW_SPACE : (navigated_ ? KANMLI_PICK : KANMLI_SPACE));
        return true;
    case FcitxKey_Return:
    case FcitxKey_KP_Enter:
        commit(ic, KANMLI_ENTER);
        return true;
    case FcitxKey_Escape:
        commit(ic, KANMLI_RAW);
        return true;
    case FcitxKey_BackSpace: {
        CandidateList l = core_->pop();
        if (l.empty()) {
            clear(ic);
        } else {
            show(ic, l);
        }
        return true;
    }
    case FcitxKey_Down:
        move(ic, 1);
        return true;
    case FcitxKey_Up:
        move(ic, -1);
        return true;
    case FcitxKey_Tab:   // Fcitx5 gives Shift+Tab as Tab with Shift
    case FcitxKey_ISO_Left_Tab:
        move(ic, (sym == FcitxKey_ISO_Left_Tab || mods.test(KeyState::Shift)) ? -1 : 1);
        return true;
    case FcitxKey_Page_Down:
        move(ic, kPageSize);
        return true;
    case FcitxKey_Page_Up:
        move(ic, -kPageSize);
        return true;
    case FcitxKey_Left:
    case FcitxKey_Right:
    case FcitxKey_Home:
    case FcitxKey_End:
    case FcitxKey_Delete:
        commit(ic, KANMLI_ENTER);
        return false;
    default:
        break;
    }

    char32_t c = Key::keySymToUnicode(sym);
    if (c == 0 || isControl(c)) {         // F1, Insert ...: keep the word, the app has the key
        commit(ic, KANMLI_ENTER);
        return false;
    }
    CandidateList l = core_->push(c);
    if (l.accepted && !l.empty()) {
        show(ic, l);
        return true;
    }
    // Not part of a word (punctuation, symbol): keep the highlighted word, then the character.
    bool before = lastArabic_;
    CommitResult r = commit(ic, KANMLI_PUNCT);
    bool arabic = r.arabic || (r.kind == "Number" && before);
    ic->commitString(utf8::UCS4ToUTF8(arabic ? arabicPunct(c) : c));
    lastArabic_ = arabic;
    return true;
}

CommitResult KanmliEngine::commit(InputContext *ic, unsigned how) {
    bool before = lastArabic_;
    int index = selected_ < static_cast<int>(list_.choices()) ? list_.choiceIndex[static_cast<size_t>(selected_)] : 0;
    CommitResult r = core_->commit(index, how);
    if (ic) ic->commitString(r.text + (r.space ? " " : ""));
    lastArabic_ = r.arabic || (r.kind == "Number" && before);
    clear(ic);
    return r;
}

void KanmliEngine::pick(InputContext *ic, int index) {
    if (!composing() || index < 0 || index >= static_cast<int>(list_.choices())) return;
    selected_ = index;
    commit(ic, KANMLI_PICK);
}

void KanmliEngine::show(InputContext *ic, const CandidateList &list) {
    list_ = list;
    ic_ = ic;
    selected_ = 0;   // `navigated_` stays: it is for the whole word, as in Composer.swift
    updateUI(ic);
}

void KanmliEngine::clear(InputContext *ic) {
    list_ = CandidateList{};
    if (ic) ic_ = nullptr;
    selected_ = 0;
    navigated_ = false;
    if (ic) updateUI(ic);
}

// The user may have turned the page with the mouse: the selection moves to the first word of that page.
void KanmliEngine::syncPage(InputContext *ic) {
    auto *pageable = dynamic_cast<PageableCandidateList *>(ic->inputPanel().candidateList().get());
    if (!pageable) return;
    int page = pageable->currentPage();
    if (page >= 0 && page != selected_ / kPageSize && page * kPageSize < static_cast<int>(list_.choices())) {
        selected_ = page * kPageSize;
    }
}

void KanmliEngine::move(InputContext *ic, int delta) {
    int n = static_cast<int>(list_.choices());
    if (n == 0) return;
    navigated_ = true;
    if (delta == 1 || delta == -1) {
        selected_ = (selected_ + delta + n) % n;   // wrap
    } else {
        selected_ = std::min(std::max(0, selected_ + delta), n - 1);
    }
    updateUI(ic);
}

void KanmliEngine::updateUI(InputContext *ic) {
    InputPanel &panel = ic->inputPanel();
    panel.reset();
    if (composing()) {
        Text preedit(list_.raw, TextFormatFlag::Underline);
        preedit.setCursor(static_cast<int>(list_.raw.size()));
        if (ic->capabilityFlags().test(CapabilityFlag::Preedit)) {
            panel.setClientPreedit(preedit);
        } else {
            panel.setPreedit(preedit);
        }
        if (list_.choices() > 0) {
            auto candidates = std::make_unique<CommonCandidateList>();
            candidates->setPageSize(kPageSize);
            candidates->setSelectionKey(KeyList{});
            candidates->setLabels({"1.", "2.", "3.", "4.", "5."});
            candidates->setLayoutHint(CandidateLayoutHint::Vertical);
            for (size_t i = 0; i < list_.choices(); i++) {
                candidates->append<Candidate>(this, static_cast<int>(i), list_.choice(i).text);
            }
            candidates->setPage(selected_ / kPageSize);
            candidates->setGlobalCursorIndex(selected_);
            panel.setCandidateList(std::move(candidates));
        }
    }
    ic->updatePreedit();
    ic->updateUserInterface(UserInterfaceComponent::InputPanel);
}

}  // namespace kanmli

FCITX_ADDON_FACTORY_V2(kanmli, kanmli::KanmliFactory);
