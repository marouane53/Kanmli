// The Kanmli input method for Fcitx5: Latin letters in, Arabic words out.
#pragma once

#include <memory>
#include <fcitx-utils/i18n.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/instance.h>

#include "core.h"

namespace kanmli {

class KanmliEngine : public fcitx::InputMethodEngineV2 {
public:
    explicit KanmliEngine(fcitx::Instance *instance, const Paths &paths = defaultPaths());

    void keyEvent(const fcitx::InputMethodEntry &entry, fcitx::KeyEvent &event) override;
    void activate(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override;
    void deactivate(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override;
    void reset(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override;

    // A row was clicked in the candidate window.
    void pick(fcitx::InputContext *ic, int index);

private:
    bool composing() const { return !list_.empty(); }
    bool handleComposing(fcitx::InputContext *ic, const fcitx::Key &key);
    bool handleIdle(fcitx::InputContext *ic, const fcitx::Key &key);
    // Commit the chosen word; `how` is a KANMLI_* commit kind.
    CommitResult commit(fcitx::InputContext *ic, unsigned how);
    // Drop the word being typed and everything about the text before it.
    void forget();
    void show(fcitx::InputContext *ic, const CandidateList &list);
    void clear(fcitx::InputContext *ic);
    void syncPage(fcitx::InputContext *ic);
    void move(fcitx::InputContext *ic, int delta);
    void updateUI(fcitx::InputContext *ic);

    fcitx::Instance *instance_;
    std::unique_ptr<Core> core_;
    // The one word being typed, and the input context it is typed in.
    fcitx::InputContext *ic_ = nullptr;
    CandidateList list_;
    int selected_ = 0;
    // The arrow keys moved the highlight: Space is then an explicit pick, even of the first word.
    bool navigated_ = false;
    // The text just before the caret is Arabic, so , ; ? become Arabic punctuation.
    bool lastArabic_ = false;
};

class KanmliFactory : public fcitx::AddonFactory {
public:
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new KanmliEngine(manager->instance());
    }
};

}  // namespace kanmli
