#include "engine.h"

#include <ctime>
#include <filesystem>
#include <fstream>
#include <fcitx-config/iniparser.h>
#include <fcitx-utils/keysym.h>
#include <fcitx-utils/log.h>
#include <fcitx-utils/misc.h>
#include <fcitx-utils/utf8.h>
#include <fcitx/candidatelist.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputpanel.h>
#include <fcitx/surroundingtext.h>

namespace kanmli {

using namespace fcitx;

namespace {

constexpr const char *kConfigFile = "conf/kanmli.conf";
constexpr uint64_t kToastMicroseconds = 1500000;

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

Settings settingsOf(const KanmliConfig &c) { return {*c.dialect, *c.previousDialect, *c.learning, *c.azertyDigits}; }

}  // namespace

// One input context, seen by the composer.
class FcitxClient : public TextClient {
public:
    FcitxClient(KanmliEngine &engine, InputContext *ic) : engine_(engine), ic_(ic) {}
    void *id() const override { return ic_; }
    void commit(const std::string &utf8) override { ic_->commitString(utf8); }
    void show(const CandidateList &list, int selected, const std::string &footer) override {
        engine_.render(ic_, list, selected, footer);
    }
    void hide() override { engine_.hide(ic_); }
    void toast(const std::string &text) override { engine_.toast(ic_, text); }
    std::optional<std::string> textBefore(size_t chars) const override { return around(chars, true); }
    std::optional<std::string> textAfter(size_t chars) const override { return around(chars, false); }
    bool deleteBefore(size_t chars) override {
        const SurroundingText &st = ic_->surroundingText();
        if (!ic_->capabilityFlags().test(CapabilityFlag::SurroundingText) || !st.isValid() || st.cursor() != st.anchor() ||
            st.cursor() < chars)
            return false;
        ic_->deleteSurroundingText(-static_cast<int>(chars), static_cast<unsigned>(chars));
        // The app tells its new text later; the copy here must not show the deleted word meanwhile.
        ic_->surroundingText().deleteText(-static_cast<int>(chars), static_cast<unsigned>(chars));
        return true;
    }
    int shownPage() const override {
        auto *pageable = dynamic_cast<PageableCandidateList *>(ic_->inputPanel().candidateList().get());
        return pageable ? pageable->currentPage() : -1;
    }

private:
    // `chars` characters of the text next to the caret, if the app tells and nothing is selected.
    std::optional<std::string> around(size_t chars, bool before) const {
        const SurroundingText &st = ic_->surroundingText();
        if (!ic_->capabilityFlags().test(CapabilityFlag::SurroundingText) || !st.isValid() || st.cursor() != st.anchor())
            return std::nullopt;
        const std::string &text = st.text();
        size_t length = utf8::lengthValidated(text);
        if (length == utf8::INVALID_LENGTH || st.cursor() > length) return std::nullopt;
        size_t from = before ? (st.cursor() > chars ? st.cursor() - chars : 0) : st.cursor();
        size_t to = before ? st.cursor() : std::min(length, st.cursor() + chars);
        if (from == to) return std::string();
        auto begin = utf8::nextNChar(text.begin(), from);
        auto end = utf8::nextNChar(begin, to - from);
        return std::string(begin, end);
    }

    KanmliEngine &engine_;
    InputContext *ic_;
};

KanmliEngine::KanmliEngine(Instance *instance, const Paths &paths)
    : instance_(instance), paths_(paths), core_(std::make_unique<Core>(paths)) {
    if (!core_->ok()) {
        FCITX_ERROR() << "Kanmli: cannot open the model " << paths.model << ". Keys pass through.";
    }
    readAsIni(config_, kConfigFile);
    composer_ = std::make_unique<Composer>(*core_, settingsOf(config_));
    // Ctrl+Shift+D (or any change by the composer) is kept in the config file.
    composer_->onSettingsChanged([this](const Settings &s) {
        config_.dialect.setValue(s.dialect);
        config_.previousDialect.setValue(s.previous);
        saveConfig();
    });
}

KanmliEngine::~KanmliEngine() = default;

void KanmliEngine::reloadConfig() {
    Dialect before = *config_.dialect;
    readAsIni(config_, kConfigFile);
    // A dialect typed into the file by hand is like one chosen in the settings.
    if (*config_.dialect != before) config_.previousDialect.setValue(before);
    applyConfig();
}

void KanmliEngine::setConfig(const RawConfig &config) {
    Dialect before = *config_.dialect;
    // true = keep the options that are not in `config` (the Fcitx5 header says the opposite; checked).
    config_.load(config, true);
    // The dialect chosen in the settings becomes the other end of Ctrl+Shift+D.
    if (*config_.dialect != before) config_.previousDialect.setValue(before);
    saveConfig();
    applyConfig();
}

void KanmliEngine::applyConfig() {
    Dialect before = composer_->settings().dialect;
    bool ranked = composer_->configure(settingsOf(config_));
    InputContext *ic = shown_.get();
    if (!ic) return;
    if (ranked) {
        FcitxClient client(*this, ic);
        composer_->redraw(client);
    } else if (!composer_->composing() && *config_.dialect != before) {
        // A toast names the old dialect.
        hide(ic);
    }
}

void KanmliEngine::saveConfig() { safeSaveAsIni(config_, kConfigFile); }

void KanmliEngine::log(const std::string &line) {
    std::filesystem::path file = std::filesystem::path(paths_.userDir).parent_path() / "kanmli.log";
    std::ofstream out(file, std::ios::app);
    std::time_t now = std::time(nullptr);
    char stamp[32];
    std::tm local{};
    localtime_r(&now, &local);
    std::strftime(stamp, sizeof stamp, "%F %T", &local);
    out << stamp << " " << line << "\n";
}

void KanmliEngine::activate(const InputMethodEntry &, InputContextEvent &) {
    composer_->forget();
    hideShown();
}

void KanmliEngine::deactivate(const InputMethodEntry &, InputContextEvent &event) {
    InputContext *ic = event.inputContext();
    FcitxClient client(*this, ic);
    // The user switched to another input method: keep the highlighted word, as Composer.swift does.
    if (event.type() == EventType::InputContextSwitchInputMethod) composer_->keepWord(client);
    // On focus-out Fcitx5 (or the app) has already committed the Latin text as typed, as it does for
    // all input methods that use a preedit. Committing the Arabic word too would add it after the
    // Latin text, so the word is dropped.
    void *old = composer_->forget();
    if (old || shown_.get() == ic) hideShown();
}

void KanmliEngine::reset(const InputMethodEntry &, InputContextEvent &event) {
    // The app moved the caret or cleared the field: the word is not wanted there.
    // Also when idle: the Arabic-punctuation state and the core context belong to the old caret place.
    if (composer_->forget(true) || shown_.get() == event.inputContext()) hideShown();
}

void KanmliEngine::keyEvent(const InputMethodEntry &, KeyEvent &event) {
    if (event.isRelease() || !core_->ok()) return;
    InputContext *ic = event.inputContext();
    // A word started in another context is not this one's.
    if (composer_->composing() && composer_->context() != ic) {
        composer_->forget();
        hideShown();
    }
    FcitxClient client(*this, ic);
    bool used = composer_->key(client, event.key(), event.rawKey().code(), event.rawKey().states());
    if (config_.debug.value()) {
        // The kind of key only: never the letters typed.
        char32_t c = Key::keySymToUnicode(event.key().sym());
        bool printable = c > 0x20 && c != 0x7f;
        log(std::string(printable ? "char" : event.key().toString()) + (used ? " used" : " passed") +
            (composer_->composing() ? " composing" : " idle"));
    }
    if (used) event.filterAndAccept();
}

void KanmliEngine::pick(InputContext *ic, int index) {
    FcitxClient client(*this, ic);
    composer_->pick(client, index);
}

void KanmliEngine::render(InputContext *ic, const CandidateList &list, int selected, const std::string &footer) {
    claim(ic);
    InputPanel &panel = ic->inputPanel();
    panel.reset();
    Text preedit(list.raw, TextFormatFlag::Underline);
    preedit.setCursor(static_cast<int>(list.raw.size()));
    if (ic->capabilityFlags().test(CapabilityFlag::Preedit)) {
        panel.setClientPreedit(preedit);
    } else {
        panel.setPreedit(preedit);
    }
    if (list.choices() > 0) {
        auto candidates = std::make_unique<CommonCandidateList>();
        candidates->setPageSize(kPageSize);
        candidates->setSelectionKey(KeyList{});
        candidates->setLabels({"1.", "2.", "3.", "4.", "5."});
        candidates->setLayoutHint(CandidateLayoutHint::Vertical);
        for (size_t i = 0; i < list.choices(); i++) {
            candidates->append<Candidate>(this, static_cast<int>(i), list.choice(i).text);
        }
        // `selected` is past the choices when the raw Latin of a reopened word is the one to keep.
        bool onChoice = selected < static_cast<int>(list.choices());
        candidates->setPage(onChoice ? selected / kPageSize : 0);
        candidates->setGlobalCursorIndex(onChoice ? selected : -1);
        panel.setCandidateList(std::move(candidates));
        panel.setAuxDown(Text(footer));
    }
    ic->updatePreedit();
    ic->updateUserInterface(UserInterfaceComponent::InputPanel);
}

void KanmliEngine::hide(InputContext *ic) {
    if (shown_.get() == ic) {
        toastTimer_.reset();
        shown_ = {};
    }
    ic->inputPanel().reset();
    ic->updatePreedit();
    ic->updateUserInterface(UserInterfaceComponent::InputPanel);
}

void KanmliEngine::hideShown() {
    if (InputContext *ic = shown_.get()) {
        hide(ic);
    } else {
        toastTimer_.reset();
    }
}

void KanmliEngine::claim(InputContext *ic) {
    InputContext *old = shown_.get();
    if (old && old != ic) hide(old);
    toastTimer_.reset();
    shown_ = ic->watch();
}

void KanmliEngine::toast(InputContext *ic, const std::string &text) {
    claim(ic);
    InputPanel &panel = ic->inputPanel();
    panel.reset();
    panel.setAuxUp(Text(text));
    ic->updateUserInterface(UserInterfaceComponent::InputPanel);
    // Anything else that draws, or hides, cancels this timer (claim, hide), so it only clears its own toast.
    toastTimer_ = instance_->eventLoop().addTimeEvent(
        CLOCK_MONOTONIC, now(CLOCK_MONOTONIC) + kToastMicroseconds, 0, [this](EventSourceTime *, uint64_t) {
            // Not hideShown(): that would destroy this timer while it runs.
            InputContext *target = shown_.get();
            shown_ = {};
            if (target) hide(target);
            return false;
        });
}

}  // namespace kanmli

FCITX_ADDON_FACTORY_V2(kanmli, kanmli::KanmliFactory);
