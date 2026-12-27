// The typing rules of Kanmli (ported from Composer.swift), without Fcitx5's input contexts: the text
// field and the screen sit behind TextClient, so the rules can be tested with a mock.
#pragma once

#include <array>
#include <chrono>
#include <functional>
#include <optional>
#include <string>
#include <utility>
#include <vector>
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
    // The text just before / after the caret, up to `chars` characters (not bytes). nullopt: the app does
    // not say, or text is selected. An app that says nothing makes Backspace and letters work as before.
    virtual std::optional<std::string> textBefore(size_t) const { return std::nullopt; }
    virtual std::optional<std::string> textAfter(size_t) const { return std::nullopt; }
    // Delete `chars` characters before the caret. False if the app cannot.
    virtual bool deleteBefore(size_t) { return false; }
};

struct Settings {
    Dialect dialect = Dialect::Darija;
    // The dialect used before: Ctrl+Shift+D switches between the two.
    Dialect previous = Dialect::Standard;
    bool learning = true;
    // On AZERTY keyboards the number-row keys of 2 3 5 6 7 8 9 give digits (they are Arabizi letters).
    bool azertyDigits = true;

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

    // A key press; `code` is the key position (the X keycode, 0 if not known). False: the key is not
    // used, the app has it.
    // `raw` are the modifiers as the keyboard gave them: Fcitx5 removes Shift and AltGr from the key of a
    // printable character, and the AZERTY rule needs them (default: the states of `key`).
    bool key(TextClient &client, const fcitx::Key &key, int code = 0, std::optional<fcitx::KeyStates> raw = std::nullopt);
    // A row was clicked in the candidate window.
    void pick(TextClient &client, int index);
    // The user left Kanmli for another input method: keep the highlighted word.
    void keepWord(TextClient &client);
    // Show the window again, or hide it.
    void redraw(TextClient &client);
    // Drop the word being typed and everything about the text before it. Returns the context that
    // had the word (null if none), so that its window can be hidden.
    // `keepHistory`: the app only moved the caret or reset; the recent words stay for the letter route.
    void *forget(bool keepHistory = false);

    // Choose a dialect; the one it replaces becomes the other end of Ctrl+Shift+D.
    void setDialect(Dialect d);
    // Take all settings (from the config file). A word that is open is ranked again when the dialect
    // changed; returns true then (the window must be drawn again).
    bool configure(const Settings &settings);
    // Called after a dialect change by the user.
    void onSettingsChanged(std::function<void(const Settings &)> f) { changed_ = std::move(f); }

    bool composing() const { return !list_.empty(); }
    const CandidateList &list() const { return list_; }
    int selected() const { return selected_; }
    void *context() const { return context_; }
    const Settings &settings() const { return settings_; }
    // Typing 1-2 Latin characters touching an Arabic word: the list offers letters, not words.
    bool letterMode() const { return letterMode_; }

    // How long a correction may follow its word.
    static constexpr std::chrono::seconds kWindow{120};
    using Clock = std::chrono::steady_clock;
    // The time, for tests.
    std::function<Clock::time_point()> now = Clock::now;

private:
    bool handleComposing(TextClient &client, const fcitx::Key &key, int code);
    bool handleIdle(TextClient &client, const fcitx::Key &key, int code);
    // The character of a key, with the AZERTY digit rule.
    char32_t charOf(const fcitx::Key &key, int code) const;
    // Letters for the Latin characters of the open word (letter mode), in `list_`.
    void rebuildLetters();
    // Backspace with nothing being typed, right after a word: bring the word back with its list.
    bool reopenAfterBackspace(TextClient &client);
    // 0 / 1 / 2 when an Arabic letter touches the caret after it / on both sides / before it.
    std::optional<int> touchingArabic(TextClient &client, bool afterJoiner) const;
    CommitResult commitLetter(TextClient &client, unsigned how);
    // After a word: learn a correction if it replaced the word that was reopened, then remember the word.
    void noteCommit(const CommitResult &r);
    // The word around the caret was edited with a letter: remember its new form (route b).
    void noteLetter(TextClient &client, const std::string &letter);
    void noteHostEdit(TextClient &client, bool backward);
    // The Arabic-or-Latin token around the caret: (the part before the caret, the part after).
    std::optional<std::pair<std::string, std::string>> tokenAround(TextClient &client) const;
    int chosenIndex() const;
    // What is highlighted first: the first item of the core.
    int firstSelection() const;
    // Learn the corrections of words edited in place.
    void finalize();
    void prune();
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

    // The word last committed, for Backspace to bring it back (Composer.swift `Anchor`).
    struct Anchor {
        std::string key, latin, word;
        int rank = 0;
        // A space followed the word: the first Backspace lets the app delete it, the next one reopens.
        bool trailingSpace = false;
        bool raw = false;   // the raw Latin was kept
    };
    std::optional<Anchor> anchor_;
    // A word reopened with Backspace, and a reopened word erased to nothing (waiting for a retype).
    struct Recent {
        std::string key, word;
        Clock::time_point time;
    };
    std::optional<Recent> reopened_, erased_;
    // Words committed in the last two minutes, so a letter added inside one is learned as a correction.
    // Kept in memory only, never stored or logged.
    struct Written {
        std::string key, original, word;
        Clock::time_point time;
        std::optional<Clock::time_point> editedAt;
    };
    std::vector<Written> history_;
    // The key states of the key being handled, as the keyboard gave them.
    fcitx::KeyStates rawStates_;
    // What each key of the number row typed last without Shift (0: not typed yet).
    std::array<char32_t, 10> unshifted_{};
    // The context of the last key: another one starts with no memory of the text before.
    void *lastContext_ = nullptr;
    void dropMemory();
    static constexpr size_t kHistorySize = 8;
    bool letterMode_ = false;
    int letterPos_ = 1;
    // Right after a joiner (ال, و): the next word attaches, no letter mode.
    bool joinerAfter_ = false;
};

}  // namespace kanmli
