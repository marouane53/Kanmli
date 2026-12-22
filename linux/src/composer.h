// The typing rules of Kanmli (ported from Composer.swift), without Fcitx5's input contexts: the text
// field and the screen sit behind TextClient, so the rules can be tested with a mock.
#pragma once

#include <functional>
#include <string>
#include <fcitx-utils/key.h>

#include "core.h"
#include "dialect.h"

namespace kanmli {

// The text field and the candidate window of one input context.
class TextClient {
public:
    virtual ~TextClient() = default;
    // Names the context: two clients of the same context give the same id.
    virtual void *id() const = 0;
    virtual void commit(const std::string &utf8) = 0;
    // The word being typed, its choices, the highlighted choice and the footer of the window.
    virtual void show(const CandidateList &list, int selected, const std::string &footer) = 0;
    virtual void hide() = 0;
    // A short message that goes away by itself.
    virtual void toast(const std::string &text) = 0;
    // The page of the candidate window now (the user may have turned it with the mouse), or -1.
    virtual int shownPage() const { return -1; }
};

struct Settings {
    Dialect dialect = Dialect::Darija;
    // The dialect used before: Ctrl+Shift+D switches between the two.
    Dialect previous = Dialect::Standard;
    bool learning = true;

    // `previous`, but never the current one.
    Dialect other() const {
        if (previous != dialect) return previous;
        return dialect == Dialect::Darija ? Dialect::Standard : Dialect::Darija;
    }
};

constexpr int kPageSize = 5;   // candidates shown at once

class Composer {
public:
    // Applies the settings to the core.
    Composer(Core &core, const Settings &settings);

    // A key press. False: the key is not used, the app has it.
    bool key(TextClient &client, const fcitx::Key &key);
    // A row was clicked in the candidate window.
    void pick(TextClient &client, int index);
    // The user left Kanmli for another input method: keep the highlighted word.
    void keepWord(TextClient &client);
    // Show the window again, or hide it.
    void redraw(TextClient &client);
    // Drop the word being typed and everything about the text before it. Returns the context that
    // had the word (null if none), so that its window can be hidden.
    void *forget();

    // Choose a dialect; the one it replaces becomes the other end of Ctrl+Shift+D.
    void setDialect(Dialect d);
    // Take all settings (from the config file). The open word is ranked again.
    void configure(const Settings &settings);
    // Called after a dialect change by the user.
    void onSettingsChanged(std::function<void(const Settings &)> f) { changed_ = std::move(f); }

    bool composing() const { return !list_.empty(); }
    const CandidateList &list() const { return list_; }
    int selected() const { return selected_; }
    void *context() const { return context_; }
    const Settings &settings() const { return settings_; }

private:
    bool handleComposing(TextClient &client, const fcitx::Key &key);
    bool handleIdle(TextClient &client, const fcitx::Key &key);
    // Commit the chosen word; `how` is a KANMLI_* commit kind.
    CommitResult commit(TextClient &client, unsigned how);
    void show(TextClient &client, const CandidateList &list);
    void showNow(TextClient &client);
    void clear(TextClient &client);
    void clearState();
    void syncPage(TextClient &client);
    void move(TextClient &client, int delta);
    void switchDialect(TextClient &client);

    Core &core_;
    Settings settings_;
    std::function<void(const Settings &)> changed_;
    // The one word being typed, and the context it is typed in.
    void *context_ = nullptr;
    CandidateList list_;
    int selected_ = 0;
    // The arrow keys moved the highlight: Space is then an explicit pick, even of the first word.
    bool navigated_ = false;
    // The text just before the caret is Arabic, so , ; ? become Arabic punctuation.
    bool lastArabic_ = false;
};

}  // namespace kanmli
