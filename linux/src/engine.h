// The Kanmli input method for Fcitx5: Latin letters in, Arabic words out.
#pragma once

#include <memory>
#include <fcitx-config/configuration.h>
#include <fcitx-config/enum.h>
#include <fcitx-utils/event.h>
#include <fcitx-utils/i18n.h>
#include <fcitx-utils/trackableobject.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/instance.h>

#include "composer.h"
#include "core.h"

namespace kanmli {

FCITX_CONFIG_ENUM_NAME_WITH_I18N(Dialect, N_("Darija"), N_("Standard"), N_("Automatic"), N_("Egyptian"),
                                 N_("Levantine"), N_("Gulf"), N_("Iraqi"));

// ~/.config/fcitx5/conf/kanmli.conf, edited with fcitx5-configtool.
FCITX_CONFIGURATION(
    KanmliConfig,
    fcitx::OptionWithAnnotation<Dialect, DialectI18NAnnotation> dialect{this, "Dialect", _("Dialect"), Dialect::Darija};
    // The dialect used before: Ctrl+Shift+D switches between the two. Set by the switch, not by hand.
    fcitx::HiddenOption<Dialect> previousDialect{this, "PreviousDialect", _("Previous dialect"), Dialect::Standard};
    fcitx::Option<bool> learning{this, "AutoLearn", _("Learn the words you choose"), true};
    fcitx::Option<bool> azertyDigits{this, "AzertyDigits", _("AZERTY keyboards: the number row types digits"), true};
    fcitx::Option<bool> debug{this, "Debug", _("Write the kind of each key (never the letters) to kanmli.log"), false};);

class FcitxClient;

class KanmliEngine : public fcitx::InputMethodEngineV2 {
public:
    explicit KanmliEngine(fcitx::Instance *instance, const Paths &paths = defaultPaths());
    ~KanmliEngine() override;

    void keyEvent(const fcitx::InputMethodEntry &entry, fcitx::KeyEvent &event) override;
    void activate(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override;
    void deactivate(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override;
    void reset(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override;
    void reloadConfig() override;
    const fcitx::Configuration *getConfig() const override { return &config_; }
    void setConfig(const fcitx::RawConfig &config) override;

    // A row was clicked in the candidate window.
    void pick(fcitx::InputContext *ic, int index);

private:
    friend class FcitxClient;

    // Window of the word: the word, the choices, the footer.
    void render(fcitx::InputContext *ic, const CandidateList &list, int selected, const std::string &footer);
    void hide(fcitx::InputContext *ic);
    void toast(fcitx::InputContext *ic, const std::string &text);
    // Clear whatever the engine drew, in whichever context it is.
    void hideShown();
    // The window of `ic` is now ours: clear the one of another context and stop the toast timer.
    void claim(fcitx::InputContext *ic);
    void applyConfig();
    void saveConfig();
    void log(const std::string &line);

    fcitx::Instance *instance_;
    Paths paths_;
    KanmliConfig config_;
    std::unique_ptr<Core> core_;
    std::unique_ptr<Composer> composer_;
    // The one context where the engine has a window now (a word or a toast).
    fcitx::TrackableObjectReference<fcitx::InputContext> shown_;
    std::unique_ptr<fcitx::EventSourceTime> toastTimer_;
};

class KanmliFactory : public fcitx::AddonFactory {
public:
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new KanmliEngine(manager->instance());
    }
};

}  // namespace kanmli
