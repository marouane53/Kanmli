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
    return (c < 0x250 && ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c >= 0xC0)) || (c >= '0' && c <= '9');
}

bool isLetterOrDigit(char32_t c) { return isWordStart(c) || c >= 0x250; }

}  // namespace

KanmliEngine::KanmliEngine(Instance *instance, const Paths &paths)
    : instance_(instance), core_(std::make_unique<Core>(paths)) {
    if (!core_->ok()) {
        FCITX_ERROR() << "Kanmli: cannot open the model " << paths.model << ". Keys pass through.";
    }
}

void KanmliEngine::activate(const InputMethodEntry &, InputContextEvent &) {
    clear(nullptr);
    core_->clearContext();
}

void KanmliEngine::deactivate(const InputMethodEntry &, InputContextEvent &event) {
    // Keep the highlighted word, as the macOS input method does when the focus moves.
    if (composing()) commit(event.inputContext(), KANMLI_ENTER);
    core_->flush();
}

void KanmliEngine::reset(const InputMethodEntry &, InputContextEvent &event) {
    if (composing()) commit(event.inputContext(), KANMLI_ENTER);
}

void KanmliEngine::keyEvent(const InputMethodEntry &, KeyEvent &event) {
    if (event.isRelease() || !core_->ok()) return;
    InputContext *ic = event.inputContext();
    bool used = composing() ? handleComposing(ic, event.key()) : handleIdle(ic, event.key());
    if (used) event.filterAndAccept();
}

bool KanmliEngine::handleIdle(InputContext *ic, const Key &key) {
    KeyStates mods = key.states() & kModifiers;
    // Shortcuts (Ctrl+A, Alt+Tab ...) belong to the app.
    if (mods.testAny(KeyStates{KeyState::Alt, KeyState::Ctrl, KeyState::Super})) return false;
    char32_t c = Key::keySymToUnicode(key.sym());
    if (c == 0 || key.sym() == FcitxKey_space) return false;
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

    // Alt+1 ... Alt+5: choose a candidate of the page.
    if (mods == KeyStates{KeyState::Alt} && sym >= FcitxKey_1 && sym <= FcitxKey_9) {
        int n = sym - FcitxKey_1;
        int first = selected_ / kPageSize * kPageSize;
        if (n < kPageSize && first + n < static_cast<int>(list_.choices())) {
            selected_ = first + n;
            navigated_ = true;
            commit(ic, KANMLI_PICK);
        }
        return true;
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
    case FcitxKey_Tab:
        move(ic, 1);
        return true;
    case FcitxKey_ISO_Left_Tab:
        move(ic, -1);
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
    if (c == 0) return false;   // Shift, Caps Lock and the like
    CandidateList l = core_->push(c);
    if (l.accepted) {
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
    CommitResult r = core_->commit(selected_, how);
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
    selected_ = 0;
    navigated_ = false;
    updateUI(ic);
}

void KanmliEngine::clear(InputContext *ic) {
    list_ = CandidateList{};
    selected_ = 0;
    navigated_ = false;
    if (ic) updateUI(ic);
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
                candidates->append<Candidate>(this, static_cast<int>(i), list_.items[i].text);
            }
            candidates->setGlobalCursorIndex(selected_);
            panel.setCandidateList(std::move(candidates));
        }
    }
    ic->updatePreedit();
    ic->updateUserInterface(UserInterfaceComponent::InputPanel);
}

}  // namespace kanmli

FCITX_ADDON_FACTORY_V2(kanmli, kanmli::KanmliFactory);
