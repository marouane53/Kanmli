#include "engine.h"

#include <ctime>
#include <filesystem>
#include <fstream>
#include <fcitx-config/iniparser.h>
#include <fcitx-utils/keysym.h>
#include <fcitx-utils/log.h>
#include <fcitx-utils/misc.h>
#include <fcitx/candidatelist.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputpanel.h>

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

Settings settingsOf(const KanmliConfig &c) { return {*c.dialect, *c.previousDialect, *c.learning}; }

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
    int shownPage() const override {
        auto *pageable = dynamic_cast<PageableCandidateList *>(ic_->inputPanel().candidateList().get());
        return pageable ? pageable->currentPage() : -1;
    }

private:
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
    readAsIni(config_, kConfigFile);
    applyConfig();
}

void KanmliEngine::setConfig(const RawConfig &config) {
    Dialect before = *config_.dialect;
    config_.load(config, true);
    // The dialect chosen in the settings becomes the other end of Ctrl+Shift+D.
    if (*config_.dialect != before) config_.previousDialect.setValue(before);
    saveConfig();
    applyConfig();
}

void KanmliEngine::applyConfig() {
    void *shown = composer_->context();
    composer_->configure(settingsOf(config_));
    // A word that is open is ranked again: show it.
    if (shown && composer_->composing()) {
        auto *ic = static_cast<InputContext *>(shown);
        FcitxClient client(*this, ic);
        composer_->redraw(client);
    }
}

void KanmliEngine::saveConfig() { safeSaveAsIni(config_, kConfigFile); }

void KanmliEngine::log(const std::string &line) {
    std::filesystem::path file = std::filesystem::path(paths_.userDir).parent_path() / "kanmli.log";
    std::ofstream out(file, std::ios::app);
    std::time_t now = std::time(nullptr);
    char stamp[32];
    std::strftime(stamp, sizeof stamp, "%F %T", std::localtime(&now));
    out << stamp << " " << line << "\n";
}

void KanmliEngine::activate(const InputMethodEntry &, InputContextEvent &) {
    if (void *old = composer_->forget()) hide(static_cast<InputContext *>(old));
}

void KanmliEngine::deactivate(const InputMethodEntry &, InputContextEvent &event) {
    InputContext *ic = event.inputContext();
    FcitxClient client(*this, ic);
    // The user switched to another input method: keep the highlighted word, as Composer.swift does.
    if (event.type() == EventType::InputContextSwitchInputMethod) composer_->keepWord(client);
    // On focus-out Fcitx5 (or the app) has already committed the Latin text as typed, as it does for
    // all input methods that use a preedit. Committing the Arabic word too would add it after the
    // Latin text, so the word is dropped.
    if (composer_->forget() == ic) hide(ic);
}

void KanmliEngine::reset(const InputMethodEntry &, InputContextEvent &) {
    // The app moved the caret or cleared the field: the word is not wanted there.
    // Also when idle: the Arabic-punctuation state and the core context belong to the old caret place.
    if (void *old = composer_->forget()) hide(static_cast<InputContext *>(old));
}

void KanmliEngine::keyEvent(const InputMethodEntry &, KeyEvent &event) {
    if (event.isRelease() || !core_->ok()) return;
    InputContext *ic = event.inputContext();
    // A word started in another context is not this one's.
    if (composer_->composing() && composer_->context() != ic) {
        if (void *old = composer_->forget()) hide(static_cast<InputContext *>(old));
    }
    FcitxClient client(*this, ic);
    bool used = composer_->key(client, event.key());
    if (config_.debug.value()) {
        // The kind of key only: never the letters typed.
        bool printable = Key::keySymToUnicode(event.key().sym()) != 0;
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
        candidates->setPage(selected / kPageSize);
        candidates->setGlobalCursorIndex(selected);
        panel.setCandidateList(std::move(candidates));
        panel.setAuxDown(Text(footer));
    }
    ic->updatePreedit();
    ic->updateUserInterface(UserInterfaceComponent::InputPanel);
}

void KanmliEngine::hide(InputContext *ic) {
    ic->inputPanel().reset();
    ic->updatePreedit();
    ic->updateUserInterface(UserInterfaceComponent::InputPanel);
}

void KanmliEngine::toast(InputContext *ic, const std::string &text) {
    InputPanel &panel = ic->inputPanel();
    panel.reset();
    panel.setAuxUp(Text(text));
    ic->updateUserInterface(UserInterfaceComponent::InputPanel);
    toastTimer_ = instance_->eventLoop().addTimeEvent(
        CLOCK_MONOTONIC, now(CLOCK_MONOTONIC) + kToastMicroseconds, 0,
        [this, ref = ic->watch()](EventSourceTime *, uint64_t) {
            // A word typed meanwhile owns the window.
            if (InputContext *target = ref.get(); target && !composer_->composing()) hide(target);
            return true;
        });
}

}  // namespace kanmli

FCITX_ADDON_FACTORY_V2(kanmli, kanmli::KanmliFactory);
