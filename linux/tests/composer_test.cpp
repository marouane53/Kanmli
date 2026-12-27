// Unit tests of the typing rules, with a mock text field instead of Fcitx5 (ported from app/Tests/main.swift,
// US QWERTY only). Needs the model: $KANMLI_DATA/type3arabi.dat.
#include <cstdio>
#include <cstdlib>
#include <unistd.h>
#include <filesystem>
#include <fstream>
#include <memory>
#include <optional>
#include <string>
#include <algorithm>
#include <chrono>
#include <vector>
#include <fcitx-utils/key.h>
#include <fcitx-utils/keysym.h>
#include <fcitx-utils/utf8.h>

#include "composer.h"

using namespace kanmli;
using fcitx::Key;
using fcitx::KeySym;
using fcitx::KeyState;
using fcitx::KeyStates;

namespace {

int passed = 0, failed = 0;

void check(bool ok, const std::string &what, const std::string &detail = "") {
    if (ok) {
        passed++;
    } else {
        failed++;
        std::fprintf(stderr, "FAIL %s %s\n", what.c_str(), detail.c_str());
    }
}

// A text field and a candidate window.
class MockClient : public TextClient {
public:
    std::string text;
    std::string lastToast;
    std::string footer;
    bool visible = false;
    int page = -1;
    // The text after the caret, and whether the app tells what is around the caret at all.
    std::string after;
    bool surrounding = true;

    void *id() const override { return const_cast<MockClient *>(this); }
    void commit(const std::string &utf8) override { text += utf8; }
    void show(const CandidateList &, int, const std::string &f) override {
        visible = true;
        footer = f;
    }
    void hide() override { visible = false; }
    void toast(const std::string &t) override { lastToast = t; }
    int shownPage() const override { return page; }
    std::optional<std::string> textBefore(size_t n) const override {
        if (!surrounding) return std::nullopt;
        std::u32string all;
        for (char32_t c : fcitx::utf8::MakeUTF8CharRange(text)) all.push_back(c);
        std::string out;
        for (size_t i = all.size() > n ? all.size() - n : 0; i < all.size(); i++) out += fcitx::utf8::UCS4ToUTF8(all[i]);
        return out;
    }
    std::optional<std::string> textAfter(size_t n) const override {
        if (!surrounding) return std::nullopt;
        std::string out;
        size_t i = 0;
        for (char32_t c : fcitx::utf8::MakeUTF8CharRange(after)) {
            if (i++ >= n) break;
            out += fcitx::utf8::UCS4ToUTF8(c);
        }
        return out;
    }
    bool deleteBefore(size_t n) override {
        if (!surrounding) return false;
        for (size_t i = 0; i < n && !text.empty(); i++) {
            while (!text.empty() && (text.back() & 0xC0) == 0x80) text.pop_back();
            if (!text.empty()) text.pop_back();
        }
        return true;
    }
    // The caret goes into `text` after `chars` characters.
    void caretAt(size_t chars) {
        std::u32string all;
        for (char32_t c : fcitx::utf8::MakeUTF8CharRange(text + after)) all.push_back(c);
        text.clear();
        after.clear();
        for (size_t i = 0; i < all.size(); i++) (i < chars ? text : after) += fcitx::utf8::UCS4ToUTF8(all[i]);
    }

    // What the app does with a key the composer did not use.
    void host(const Key &k) {
        if (k.states().testAny(KeyStates{KeyState::Ctrl, KeyState::Alt, KeyState::Super})) return;
        if (k.sym() == FcitxKey_BackSpace) {
            while (!text.empty() && (text.back() & 0xC0) == 0x80) text.pop_back();
            if (!text.empty()) text.pop_back();
        } else if (k.sym() == FcitxKey_space) {
            text += " ";
        } else if (k.sym() == FcitxKey_Return) {
            text += "\n";
        } else if (char32_t c = Key::keySymToUnicode(k.sym()); c != 0 && c >= 0x20) {
            text += fcitx::utf8::UCS4ToUTF8(c);
        }
    }
};

std::string dataDir() {
    const char *d = std::getenv("KANMLI_DATA");
    return d ? d : "";
}

// Folders for one run; all are removed when the test ends.
std::filesystem::path scratchRoot() {
    static const std::filesystem::path root = [] {
        auto p = std::filesystem::temp_directory_path() / ("kanmli-composer-test-" + std::to_string(getpid()));
        std::filesystem::remove_all(p);
        std::filesystem::create_directories(p);
        std::atexit([] { std::filesystem::remove_all(std::filesystem::temp_directory_path() / ("kanmli-composer-test-" + std::to_string(getpid()))); });
        return p;
    }();
    return root;
}

std::filesystem::path scratch() {
    static int n = 0;
    auto p = scratchRoot() / std::to_string(n++);
    std::filesystem::create_directories(p);
    return p;
}

// A core, a composer and a text field.
struct Typist {
    std::unique_ptr<Core> core;
    std::unique_ptr<Composer> composer;
    MockClient client;

    explicit Typist(const Settings &s = {}, const std::filesystem::path &user = scratch() / "user", const std::string &words = "") {
        Paths p{dataDir() + "/type3arabi.dat", words, user.string()};
        core = std::make_unique<Core>(p);
        composer = std::make_unique<Composer>(*core, s);
    }
    void press(const Key &k, int code = 0, std::optional<KeyStates> raw = std::nullopt) {
        if (!composer->key(client, k, code, raw)) client.host(k);
    }
    void key(KeySym sym, KeyStates mods = KeyStates{}, int code = 0) { press(Key(sym, mods), code); }
    void type(const std::string &s) {
        for (char32_t c : fcitx::utf8::MakeUTF8CharRange(s)) {
            if (c == ' ') {
                key(FcitxKey_space);
            } else if (c >= 'A' && c <= 'Z') {
                key(static_cast<KeySym>(c), KeyState::Shift);
            } else {
                key(static_cast<KeySym>(Key::keySymFromUnicode(c)));
            }
        }
    }
    const CandidateList &list() { return composer->list(); }
    // The word of the choice i.
    std::string choice(size_t i) { return list().choice(i).text; }
};

const KeyStates kCtrlShift{KeyState::Ctrl, KeyState::Shift};

}  // namespace

int main() {
    if (dataDir().empty()) {
        std::fprintf(stderr, "KANMLI_DATA is not set\n");
        return 2;
    }

    {   // typing
        Typist t;
        t.type("wach 3ndek lwa9t daba ");
        check(t.client.text == "واش عندك الوقت دابا ", "Darija sentence with Space only", t.client.text);

        t = Typist();
        t.type("hal yumkin ta2jil almaw3id ");
        check(t.client.text == "هل يمكن تأجيل الموعد ", "standard sentence, in Darija", t.client.text);

        Settings standard;
        standard.dialect = Dialect::Standard;
        Typist s(standard);
        s.type("hal yumkin ta2jil almaw3id ");
        check(s.client.text == "هل يمكن تأجيل الموعد ", "standard sentence, in standard Arabic", s.client.text);

        Typist k;
        k.key(FcitxKey_a);
        check(k.list().raw == "a", "the a key types a", k.list().raw);
    }

    {   // Enter, Esc, Shift+Space, mixed Arabic and Latin
        Typist t;
        t.type("daba");
        t.key(FcitxKey_Return);
        check(t.client.text == "دابا", "Enter inserts without space or newline", t.client.text);

        t = Typist();
        t.type("Zoom");
        t.key(FcitxKey_Escape);
        check(t.client.text == "Zoom", "Esc keeps the Latin", t.client.text);

        t = Typist();
        t.type("wach ");
        t.type("Zoom");
        t.key(FcitxKey_space, KeyState::Shift);
        t.type("daba ");
        check(t.client.text == "واش Zoom دابا ", "mixed Arabic and Latin on one line", t.client.text);
    }

    {   // choosing another candidate: arrow, Tab, Alt+number, click
        Typist t;
        t.type("salam");
        std::string second = t.choice(1);
        t.key(FcitxKey_Down);
        t.key(FcitxKey_space);
        check(t.client.text == second + " ", "Down then Space inserts the second candidate", t.client.text);

        t = Typist();
        t.type("salam");
        t.key(FcitxKey_2, KeyState::Alt);
        check(t.client.text == second + " ", "Alt+2 inserts the second candidate", t.client.text);

        t = Typist();
        t.type("salam");
        t.key(FcitxKey_Tab);
        t.key(FcitxKey_Tab);
        t.key(FcitxKey_Tab, KeyState::Shift);
        t.key(FcitxKey_Return);
        check(t.client.text == second, "Tab, Tab, Shift+Tab then Enter", t.client.text);

        t = Typist();
        t.type("salam");
        t.composer->pick(t.client, 1);
        check(t.client.text == second + " ", "clicking a row inserts it", t.client.text);

        t = Typist();
        t.type("salam");
        size_t n = t.list().choices();
        t.key(FcitxKey_Up);
        check(t.composer->selected() == static_cast<int>(n) - 1, "Up from the first wraps to the last choice");

        t = Typist();
        t.type("salam");
        check(t.list().choices() > 5, "salam has more than one page");
        std::string sixth = t.choice(5);
        t.client.page = 1;   // the user turned the page with the mouse
        t.key(FcitxKey_space);
        check(t.client.text == sixth + " ", "Space after a mouse page turn takes the first word of that page", t.client.text);
    }

    {   // Backspace
        Typist t;
        t.type("wachx");
        t.key(FcitxKey_BackSpace);
        check(t.list().raw == "wach" && t.client.text.empty(), "Backspace while typing edits the Latin", t.list().raw);
        for (int i = 0; i < 4; i++) t.key(FcitxKey_BackSpace);
        check(!t.composer->composing() && t.client.text.empty(), "Backspace to empty ends the word");
    }

    {   // punctuation and numbers
        Typist t;
        t.type("kidayr?");
        check(t.client.text.size() >= 2 && t.client.text.substr(t.client.text.size() - 2) == "؟" && !t.composer->composing(),
              "? after an Arabic word gives ؟", t.client.text);

        t = Typist();
        t.type("wach,");
        check(t.client.text == "واش،", ", after an Arabic word gives ،", t.client.text);

        t = Typist();
        t.type("daba ;");
        check(t.client.text == "دابا ؛", "; after an Arabic word and a space gives ؛", t.client.text);

        t = Typist();
        t.type("ok");
        t.key(FcitxKey_Escape);
        t.type("?");
        check(t.client.text == "ok?", "? after Latin stays ?", t.client.text);

        t = Typist();
        t.type("2026 ");
        check(t.client.text == "2026 ", "digits only stay a number", t.client.text);

        t = Typist();
        t.type("wach");
        t.key(FcitxKey_Return);
        t.key(FcitxKey_emdash);
        t.type(",");
        check(t.client.text == "واش—،", "a dash does not end the Arabic punctuation state", t.client.text);
    }

    {   // dialects and Ctrl+Shift+D
        Settings s;
        s.dialect = Dialect::Darija;
        s.previous = Dialect::Standard;
        Typist t(s);
        int changes = 0;
        t.composer->onSettingsChanged([&](const Settings &) { changes++; });
        t.type("ila");
        t.key(FcitxKey_d, kCtrlShift);
        check(t.composer->settings().dialect == Dialect::Standard && t.list().dialect == "MSA" && t.list().raw == "ila",
              "Ctrl+Shift+D switches to standard Arabic and ranks the open word again", t.list().dialect);
        check(changes == 1, "a dialect switch is reported once");
        t.key(FcitxKey_space);
        t.key(FcitxKey_d, kCtrlShift);
        check(t.composer->settings().dialect == Dialect::Darija && t.client.lastToast.find("Darija") != std::string::npos,
              "Ctrl+Shift+D between words switches back and shows a toast", t.client.lastToast);
        t.composer->setDialect(Dialect::Egyptian);
        check(t.composer->settings().dialect == Dialect::Egyptian && t.composer->settings().previous == Dialect::Darija,
              "choosing Egyptian keeps Darija for Ctrl+Shift+D");
        t.key(FcitxKey_d, kCtrlShift);
        check(t.composer->settings().dialect == Dialect::Darija && t.composer->settings().previous == Dialect::Egyptian,
              "Ctrl+Shift+D goes back to Darija");
        t.key(FcitxKey_d, kCtrlShift);
        check(t.composer->settings().dialect == Dialect::Egyptian, "and to Egyptian again: the last two used");

        // The settings are remembered by a new session.
        Typist t2(t.composer->settings());
        t2.type("ila");
        check(t2.list().dialect == "EGY", "the dialect is remembered by a new session", t2.list().dialect);

        const std::pair<Dialect, const char *> codes[] = {{Dialect::Darija, "MAG"}, {Dialect::Standard, "MSA"},
                                                           {Dialect::Egyptian, "EGY"}, {Dialect::Levantine, "LEV"},
                                                           {Dialect::Gulf, "GLF"}, {Dialect::Iraqi, "IRQ"}};
        for (auto &[d, code] : codes) {
            t2.composer->setDialect(d);
            check(t2.core->current().dialect == code, std::string("the dialect ") + dialectLabel(d) + " reaches the core",
                  t2.core->current().dialect);
        }

        check(dialectFooter(Dialect::Automatic, "MAG") == "تلقائي (مغربي) · Automatic", "Automatic shows its guess in the footer");
        check(dialectFooter(Dialect::Darija, "MAG") == "دارجة · Darija" && dialectFooter(Dialect::Standard, "MSA") == "فصحى · Standard",
              "the footer of a fixed dialect");

        Settings same;
        same.dialect = Dialect::Standard;
        same.previous = Dialect::Standard;
        check(same.other() == Dialect::Darija, "the other end is never the current dialect");

        // The settings page changes the dialect while a word is open: it is ranked again.
        Typist t3;
        t3.type("ila");
        Settings changed = t3.composer->settings();
        changed.dialect = Dialect::Standard;
        check(t3.composer->configure(changed), "a new dialect asks for a redraw");
        check(t3.list().dialect == "MSA" && t3.list().raw == "ila", "a new dialect from the config ranks the open word again");

        // Another option (not the dialect) leaves Automatic with what it has learned, and the word as it is.
        Settings automatic;
        automatic.dialect = Dialect::Automatic;
        Typist t4(automatic);
        t4.type("wach 3ndek lwa9t daba ");
        t4.type("wach");
        std::string adapted = t4.list().dialect, word = t4.choice(0);
        Settings learningOff = t4.composer->settings();
        learningOff.learning = false;
        check(!t4.composer->configure(learningOff), "an option other than the dialect asks for no redraw");
        check(t4.core->current().dialect == adapted,
              "Automatic keeps its guess when another option changes", t4.core->current().dialect);
        size_t before = t4.client.text.size();
        t4.key(FcitxKey_space);
        check(t4.client.text.substr(before) == word + " ", "the highlighted word is committed after an option change", t4.client.text);
    }

    {   // Backspace: the first deletes the space, the second brings the word back
        Typist t;
        t.type("wachx");
        t.key(FcitxKey_BackSpace);
        check(t.list().raw == "wach" && t.client.text.empty(), "Backspace while typing edits the Latin");
        for (int i = 0; i < 4; i++) t.key(FcitxKey_BackSpace);
        check(!t.composer->composing() && t.client.text.empty(), "Backspace to empty ends the word");

        t = Typist();
        t.type("salam ");
        std::string first = t.client.text;
        t.key(FcitxKey_BackSpace);
        check(t.client.text == first.substr(0, first.size() - 1), "the first Backspace after Space deletes the space", t.client.text);
        t.key(FcitxKey_BackSpace);
        check(t.composer->composing() && t.list().raw == "salam" && t.client.text.empty(),
              "the second Backspace reopens the word as its Latin", t.client.text);
        std::string second = t.choice(1);
        t.key(FcitxKey_Down);
        t.key(FcitxKey_space);
        check(t.client.text == second + " ", "the word chosen again replaces the old one", t.client.text);

        t = Typist();   // the word committed without a space (Enter): the first Backspace reopens it
        t.type("salam");
        t.key(FcitxKey_Return);
        t.key(FcitxKey_BackSpace);
        check(t.composer->composing() && t.list().raw == "salam", "Backspace after Enter reopens the word");

        t = Typist();   // the text before the caret changed: Backspace just deletes
        t.type("daba ");
        t.key(FcitxKey_BackSpace);
        t.client.text += "x";
        t.key(FcitxKey_BackSpace);
        check(!t.composer->composing(), "no reopen when the text before the caret is not the word");

        t = Typist();   // an app that says nothing about its text
        t.client.surrounding = false;
        t.type("daba ");
        std::string typed = t.client.text;
        t.key(FcitxKey_BackSpace);
        t.key(FcitxKey_BackSpace);
        check(!t.composer->composing() && t.client.text.size() < typed.size() - 1, "no reopen when the app does not tell its text");

        t = Typist();   // another key between: nothing to reopen
        t.type("daba ");
        t.key(FcitxKey_BackSpace);
        t.key(FcitxKey_Left);
        t.key(FcitxKey_BackSpace);
        check(!t.composer->composing(), "no reopen after another key");
    }

    {   // letters inside an Arabic word
        Typist t;
        t.type("9dim ");
        std::string word = t.client.text.substr(0, t.client.text.size() - 1);
        check(word == "قدم", "precondition: 9dim gives قدم first", word);
        t.client.text = word;
        t.client.caretAt(2);   // قد|م
        t.type("i");
        check(t.composer->letterMode() && t.choice(0) == "ي", "inside a word, i gives letters, ي first", t.choice(0));
        t.key(FcitxKey_space);
        check(t.client.text == "قدي", "Space inserts the letter, no space", t.client.text);

        t = Typist();
        t.type("daba ");
        t.client.text = t.client.text.substr(0, t.client.text.size() - 1);
        t.client.caretAt(1);
        t.type("a");
        bool ok = t.composer->letterMode() && t.choice(0) == "ا";
        std::string letters;
        for (size_t i = 0; i < t.list().choices(); i++) letters += t.choice(i) + " ";
        check(ok && letters.find("ى") != std::string::npos && letters.find("ع") != std::string::npos,
              "a inside a word offers ا first, and ى ع", letters);
        t.key(FcitxKey_Escape);
        check(t.client.text.find('a') != std::string::npos, "Esc keeps the Latin letter", t.client.text);

        t = Typist();
        t.type("daba ");
        t.client.text = t.client.text.substr(0, t.client.text.size() - 1);
        t.client.caretAt(2);
        t.type("t");
        std::vector<std::string> l;
        for (size_t i = 0; i < t.list().choices(); i++) l.push_back(t.choice(i));
        auto has = [&](const char *x) { return std::find(l.begin(), l.end(), x) != l.end(); };
        check(has("ت") && has("ط") && has("ة"), "t inside a word offers ت ط ة");
        t.key(FcitxKey_2, KeyState::Alt);
        check(t.client.text.rfind("دا" + l[1], 0) == 0, "Alt+2 inserts the second letter", t.client.text);
        t.client.caretAt(1);
        t.type("bar");
        check(!t.composer->letterMode() && t.list().choices() > 1, "three characters: words again");
        t.key(FcitxKey_Escape);

        t = Typist();   // the end of an Arabic word and no text after: a letter after the word
        t.type("daba");
        t.key(FcitxKey_Return);
        t.type("a");
        check(t.composer->letterMode(), "a letter right after an Arabic word is a letter");
        t.key(FcitxKey_Escape);

        t = Typist();   // the letters need to know the text: without it, words
        t.client.surrounding = false;
        t.type("daba ");
        t.client.text = "دبا";
        t.type("a");
        check(!t.composer->letterMode(), "no letter mode when the app does not tell its text");
        t.key(FcitxKey_Escape);
    }

    {   // review round 1: the keyboard's own modifiers, letter mode and the dialect, state that must not leak
        Typist t;   // Shift+2 on QWERTY is @: Fcitx5 gives the key without Shift, the raw states have it
        t.press(Key(FcitxKey_at), 11, KeyStates{KeyState::Shift});
        check(!t.composer->composing() && t.client.text == "@", "QWERTY Shift+2 stays @ (raw Shift)", t.client.text);
        t = Typist();   // AltGr+2 on AZERTY is ~
        t.press(Key(FcitxKey_asciitilde), 11, KeyStates{KeyState::Mod5});
        check(!t.composer->composing() && t.client.text == "~", "AZERTY AltGr+2 stays ~ (raw AltGr)", t.client.text);

        t = Typist();   // Ctrl+Shift+D inside letter mode keeps the letters
        t.type("9dim ");
        t.client.text = "قدم";
        t.client.after.clear();
        t.client.caretAt(2);
        t.type("i");
        check(t.composer->letterMode() && t.choice(0) == "ي", "precondition: letter list");
        t.key(FcitxKey_d, kCtrlShift);
        check(t.composer->letterMode() && t.choice(0) == "ي" && t.list().raw == "i", "the dialect switch keeps the letters", t.choice(0));
        t.key(FcitxKey_space);
        check(t.client.text == "قدي" && t.client.after == "م", "and Space inserts the letter", t.client.text);

        t = Typist();   // Left while a word is open: the old anchor does not reopen later
        t.type("daba");
        t.key(FcitxKey_Left);
        t.key(FcitxKey_BackSpace);
        check(!t.composer->composing(), "no reopen after a cursor key");

        t = Typist();   // another context does not inherit the anchor
        t.type("daba ");
        t.key(FcitxKey_BackSpace);
        MockClient other;
        other.text = t.client.text;
        check(!t.composer->key(other, Key(FcitxKey_BackSpace)) && !t.composer->composing(), "another context does not reopen the word of the first");
    }

    {   // review round 2
        Typist t;
        t = Typist();   // Alt+Shift+2 picks the second word (Fcitx5 gives the key without Shift)
        t.type("salam");
        std::string second = t.choice(1);
        t.press(Key(FcitxKey_at, KeyState::Alt), 11, KeyStates{KeyState::Alt, KeyState::Shift});
        check(t.client.text == second + " ", "Alt+Shift+2 picks the second word", t.client.text);

        t = Typist();   // a shortcut after a joiner: the next letter inside a word is a letter again
        t.type("el");
        t.key(FcitxKey_space);
        t.key(FcitxKey_Left, KeyState::Ctrl);
        t.client.text = "قدم";
        t.client.after.clear();
        t.client.caretAt(2);
        t.type("i");
        check(t.composer->letterMode(), "after a shortcut the joiner rule is over");
        t.key(FcitxKey_Escape);

        t = Typist();   // the same when punctuation ends the joiner
        t.type("w");
        t.client.after = "دم";
        t.type("?");
        t.type("i");
        check(t.client.text == "و؟" && t.composer->letterMode(), "after punctuation the joiner rule is over", t.client.text);
        t.key(FcitxKey_Escape);

        t = Typist(Settings{Dialect::Darija, Dialect::Standard, false});   // learning off
        t.type("salam");
        t.key(FcitxKey_Escape);
        t.key(FcitxKey_BackSpace);
        check(t.composer->composing() && t.composer->selected() >= static_cast<int>(t.list().choices()),
              "reopen after Esc highlights the Latin", std::to_string(t.composer->selected()));
        t.client.page = 0;
        t.key(FcitxKey_Return);
        check(t.client.text == "salam", "Enter keeps the Latin that was highlighted", t.client.text);
        t = Typist(Settings{Dialect::Darija, Dialect::Standard, false});
        t.type("salam");
        t.key(FcitxKey_Escape);
        t.key(FcitxKey_BackSpace);
        t.key(FcitxKey_Down);
        check(t.composer->selected() == 0, "Down leaves the raw Latin for the first word", std::to_string(t.composer->selected()));

        t = Typist();   // the same with learning on, where the Latin text moves to the top of the list
        for (int round = 0; round < 3; round++) {
            t.client.text.clear();
            t.type("salam");
            t.key(FcitxKey_Escape);
            t.key(FcitxKey_BackSpace);
            check(t.composer->composing(), "learning on: Backspace after Esc reopens");
            t.key(FcitxKey_Return);
            check(t.client.text == "salam", "learning on: Esc, reopen, Enter keeps the Latin", t.client.text);
        }
        for (auto end : {FcitxKey_space, FcitxKey_Return}) {   // the kept Latin is then the first proposal
            t = Typist();
            t.type("salam");
            t.key(FcitxKey_Escape);
            t.client.text.clear();
            t.type("salam");
            check(t.composer->selected() >= static_cast<int>(t.list().choices()), "a kept Latin word is highlighted first");
            t.key(end);
            check(t.client.text == (end == FcitxKey_space ? "salam " : "salam"), "a kept Latin word stays Latin", t.client.text);
        }
        t = Typist();
        t.type("salam");
        t.key(FcitxKey_Escape);
        t.type(" ");
        t.type("salam");
        t.key(FcitxKey_d, KeyStates{KeyState::Ctrl, KeyState::Shift});
        check(t.composer->composing() && t.composer->selected() == (t.list().items[0].kind == "RawLatin" ? static_cast<int>(t.list().choices()) : 0),
              "a dialect switch highlights the first item of the core", std::to_string(t.composer->selected()));
        t = Typist();
        t.type("salam");
        t.key(FcitxKey_Escape);
        t.type(" ");
        t.type("salam");
        const int choices = static_cast<int>(t.list().choices());
        t.key(FcitxKey_Page_Up);
        check(choices > 5 && t.composer->selected() == choices - 5, "Page Up from the raw Latin goes back five words",
              std::to_string(t.composer->selected()) + " of " + std::to_string(choices));

        t = Typist();   // a digit is also in the list as a number: the raw text is the one that was kept
        t.type("2");
        t.key(FcitxKey_Escape);
        t.key(FcitxKey_BackSpace);
        check(t.composer->composing() && t.composer->selected() >= static_cast<int>(t.list().choices()),
              "reopen after Esc highlights the raw digit", std::to_string(t.composer->selected()));

        t = Typist();   // the same for an Arabic word that was picked: learning moves it to the top
        t.type("salam");
        t.key(FcitxKey_Down);
        t.key(FcitxKey_Down);
        t.key(FcitxKey_Return);
        const std::string picked = t.client.text;
        t.key(FcitxKey_BackSpace);
        check(t.composer->composing(), "learning on: Backspace after a pick reopens");
        t.key(FcitxKey_Return);
        check(!picked.empty() && t.client.text == picked, "learning on: pick, reopen, Enter keeps the pick",
              picked + " / " + t.client.text);

        {   // leaving the text field writes the votes that waited for a correction
            auto dir = scratch() / "settle";
            auto size = [&] {
                uintmax_t n = 0;
                for (const auto &e : std::filesystem::recursive_directory_iterator(dir))
                    if (e.is_regular_file()) n += e.file_size();
                return n;
            };
            Typist v({}, dir);
            v.type("wach ");
            v.core->flush();
            auto before = size();
            v.composer->forget(true);   // the caret moved: a correction may still come
            v.core->flush();
            check(size() == before, "a caret move writes no waiting vote");
            v.composer->forget();
            v.core->flush();
            check(size() > before, "leaving the field writes the waiting vote");
        }

        t = Typist();   // the app reports the inline preedit as text: the letter route still learns
        {
            auto dirI = scratch() / "route-b-preedit";
            {
                Typist u(Settings{}, dirI);
                u.type("9dim ");
                u.client.text = "قد";
                u.client.after = "م";
                u.type("i");
                u.client.text += "i";   // the app shows the preedit in its text
                u.key(FcitxKey_space);
                u.client.text = "قديم";
                u.client.after.clear();
                u.type("daba ");
            }
            Typist u(Settings{}, dirI);
            u.type("9dim");
            check(u.choice(0) == "قديم", "route b: an inline preedit in the text does not stop the learning", u.choice(0));
        }

        auto top = [](const std::filesystem::path &dir, const std::string &latin) {
            Typist t(Settings{}, dir);
            t.type(latin);
            return t.choice(0);
        };
        // Route a for real: the reopened word is edited (two letters erased), not erased to nothing.
        auto dirA = scratch() / "route-a";
        {
            Typist t(Settings{}, dirA);
            t.type("9dim ");
            t.key(FcitxKey_BackSpace);
            t.key(FcitxKey_BackSpace);
            t.key(FcitxKey_BackSpace);
            t.key(FcitxKey_BackSpace);
            check(t.list().raw == "9d", "route a: two letters erased", t.list().raw);
            t.type("iim");
            size_t i = 0;
            while (i < t.list().choices() && t.choice(i) != "قديم") i++;
            check(i < 5, "route a: قديم is on the first page for 9diim");
            for (size_t k = 0; k < i; k++) t.key(FcitxKey_Down);
            t.key(FcitxKey_Return);
        }
        check(top(dirA, "9dim") == "قديم", "route a: 9dim learns the other word", top(dirA, "9dim"));

        // Arabic punctuation next to the word does not stop route b.
        auto dirP = scratch() / "route-b-punct";
        {
            Typist t(Settings{}, dirP);
            t.type("9dim ");
            t.client.text = "قدم";
            t.client.after = "،";
            t.client.caretAt(2);
            t.type("i");
            t.key(FcitxKey_space);
            t.client.caretAt(100);
            t.type("daba ");
        }
        check(top(dirP, "9dim") == "قديم", "route b: an Arabic comma next to the word does not stop the learning", top(dirP, "9dim"));

        // The letter is deleted again with Backspace: nothing is learned.
        auto dirU = scratch() / "route-b-undo";
        {
            Typist t(Settings{}, dirU);
            t.type("9dim ");
            t.client.text = "قدم";
            t.client.after.clear();
            t.client.caretAt(2);
            t.type("i");
            t.key(FcitxKey_space);   // قدي|م
            t.key(FcitxKey_BackSpace);   // the app deletes ي
            check(t.client.text == "قد", "the letter is deleted again", t.client.text);
            t.client.caretAt(100);
            t.type("daba ");
        }
        check(top(dirU, "9dim") == "قدم", "guard: a letter that was deleted again teaches nothing", top(dirU, "9dim"));
    }

    {   // a joiner's next word attaches: no letter mode
        Typist t;
        t.type("el ");
        t.type("yom");
        check(!t.composer->letterMode(), "after the article joiner, typing continues the word");
        t.key(FcitxKey_space);
        check(t.client.text.rfind("ال", 0) == 0 && t.client.text.rfind("ال ", 0) != 0, "el + yom attaches", t.client.text);
    }

    {   // corrections: route a (reopen and choose another), route c (reopen, erase, retype), route b (a letter)
        auto top = [](const std::filesystem::path &dir, const std::string &latin) {
            Typist t(Settings{}, dir);
            t.type(latin);
            return t.choice(0);
        };
        auto dir = scratch() / "learn-a";
        std::string first, wanted;
        {
            Typist t(Settings{}, dir);
            t.type("9dim ");
            first = t.client.text.substr(0, t.client.text.size() - 1);
            t.key(FcitxKey_BackSpace);
            t.key(FcitxKey_BackSpace);
            check(t.composer->composing() && t.list().raw == "9dim", "route a: Backspace twice reopens");
            for (int i = 0; i < 4; i++) t.key(FcitxKey_BackSpace);
            t.type("9diim");
            size_t i = 0;
            while (i < t.list().choices() && t.choice(i) != "قديم") i++;
            check(i < 5, "route a: قديم is on the first page for 9diim");
            for (size_t k = 0; k < i; k++) t.key(FcitxKey_Down);
            t.key(FcitxKey_Return);   // not Alt+digit: an explicit pick teaches the core by itself
            wanted = t.client.text;
        }
        check(wanted == "قديم" && first != wanted, "route a/c: the retyped word is on screen", wanted);
        check(top(dir, "9dim") == "قديم", "route c: 9dim learns the retyped word", top(dir, "9dim"));

        // Route b: a letter added inside the word, then the next word.
        auto dirB = scratch() / "learn-b";
        {
            Typist t(Settings{}, dirB);
            t.type("9dim ");
            t.client.text = "قدم";
            t.composer->forget(true);   // the app resets Fcitx5 when the caret moves: the recent words stay
            t.client.caretAt(2);
            t.type("i");
            t.key(FcitxKey_space);
            check(t.client.text == "قدي" && t.client.after == "م", "route b: the letter is inserted", t.client.text);
            t.client.caretAt(t.client.text.size() + t.client.after.size());
            t.type("daba ");
        }
        check(top(dirB, "9dim") == "قديم", "route b: the edited word is learned for the original Latin", top(dirB, "9dim"));

        // A Latin letter left inside the word teaches nothing; neither does a late edit.
        auto dirG = scratch() / "learn-guard";
        {
            Typist t(Settings{}, dirG);
            t.type("9dim ");
            t.client.text = "قدم";
            t.client.caretAt(2);
            t.type("i");
            t.key(FcitxKey_Escape);
            t.client.caretAt(t.client.text.size() + t.client.after.size());
            t.type("daba ");
        }
        check(top(dirG, "9dim") == "قدم", "guard: a Latin letter inside the word teaches nothing", top(dirG, "9dim"));
        auto dirL = scratch() / "learn-late-b";
        {
            Typist t(Settings{}, dirL);
            t.type("9dim ");
            auto later = Composer::Clock::now() + std::chrono::seconds(300);
            t.composer->now = [later] { return later; };
            t.client.text = "قدم";
            t.client.caretAt(2);
            t.type("i");
            t.key(FcitxKey_space);
            t.client.caretAt(t.client.text.size() + t.client.after.size());
            t.type("daba ");
        }
        check(top(dirL, "9dim") == "قدم", "guard: an edit five minutes later teaches nothing", top(dirL, "9dim"));
    }

    {   // AZERTY: the number row types digits (key positions 10-19 are 1 2 3 4 5 6 7 8 9 0)
        Typist t;
        t.key(FcitxKey_eacute, KeyStates{}, 11);   // the key of 2
        check(t.composer->composing() && t.list().raw == "2", "AZERTY: the key of 2 starts a word with 2", t.list().raw);
        t.key(FcitxKey_apostrophe, KeyStates{}, 13);   // the key of 4 after another digit than 3 and 7: 4
        check(t.list().raw == "24", "AZERTY: the key of 4 gives 4 after 2", t.list().raw);
        t.key(FcitxKey_Escape);

        t = Typist();
        t.key(FcitxKey_quotedbl, KeyStates{}, 12);   // the key of 3
        t.key(FcitxKey_apostrophe, KeyStates{}, 13);   // 3' stays an apostrophe
        check(t.composer->composing() && t.list().raw == "3'", "AZERTY: 3' stays an apostrophe", t.list().raw);
        t.key(FcitxKey_Escape);

        // Shift: a French layout sends the digit. Fcitx5 takes Shift out of the key; the raw states have it.
        const KeyStates shift{KeyState::Shift};
        struct { int code; KeySym sym; const char *text; bool word; } french[] = {
            {11, FcitxKey_2, "é", true}, {12, FcitxKey_3, "\"", false}, {14, FcitxKey_5, "(", false}, {15, FcitxKey_6, "-", false},
            {16, FcitxKey_7, "è", true}, {17, FcitxKey_8, "_", false},   {18, FcitxKey_9, "ç", true}};
        for (const auto &k : french) {
            t = Typist();
            t.press(Key(k.sym), k.code, shift);
            check(t.composer->composing() == k.word, std::string("AZERTY: Shift starts a word only with a letter: ") + k.text);
            if (k.word) t.key(FcitxKey_Escape);
            check(t.client.text == k.text, std::string("AZERTY: Shift gives ") + k.text, t.client.text);
        }
        for (auto [code, sym, text] : {std::tuple{10, FcitxKey_1, "1"}, {13, FcitxKey_4, "4"}, {19, FcitxKey_0, "0"}}) {
            t = Typist();
            t.press(Key(sym), code, shift);
            t.key(FcitxKey_Escape);
            check(t.client.text == text, std::string("AZERTY: Shift still gives ") + text, t.client.text);
        }
        t = Typist();   // inside a word: the word, then the character
        t.type("salam");
        t.press(Key(FcitxKey_5), 14, shift);
        check(t.client.text == "سلام(" || t.client.text == "سالم(", "AZERTY: Shift+5 after a word gives (", t.client.text);

        t = Typist();   // Belgian: the key of 8 types ! without Shift
        t.key(FcitxKey_exclam, KeyStates{}, 17);
        t.key(FcitxKey_Escape);
        t.client.text.clear();
        t.press(Key(FcitxKey_8), 17, shift);
        check(t.client.text == "!", "Belgian: Shift gives what the key typed before", t.client.text);

        Settings off;
        off.azertyDigits = false;
        t = Typist(off);
        t.press(Key(FcitxKey_2), 11, shift);
        check(t.list().raw == "2", "AZERTY digits off: Shift gives the digit", t.list().raw);
        t = Typist(off);
        t.key(FcitxKey_eacute, KeyStates{}, 11);
        check(!t.composer->composing() || t.list().raw != "2", "AZERTY digits off: the key gives its character", t.list().raw);
        t.key(FcitxKey_Escape);

        t = Typist();   // QWERTY is not changed
        t.key(FcitxKey_2, KeyStates{}, 11);
        check(t.composer->composing() && t.list().raw == "2", "QWERTY: the key of 2 gives 2");
        t.key(FcitxKey_Escape);
        t.client.text.clear();
        t.press(Key(FcitxKey_parenleft), 18, shift);
        check(!t.composer->composing() && t.client.text == "(", "QWERTY: Shift+9 gives (", t.client.text);
    }

    {   // other keys while typing
        Typist t;
        t.type("daba");
        t.key(FcitxKey_s, KeyState::Ctrl);
        check(!t.composer->composing() && t.client.text == "دابا", "Ctrl+S keeps the highlighted word first", t.client.text);

        t = Typist();
        t.type("slm");
        t.key(FcitxKey_Caps_Lock);
        check(t.composer->composing(), "a lock key does not end the word");
        std::string highlighted = t.choice(0);
        t.composer->keepWord(t.client);
        check(!t.composer->composing() && t.client.text == highlighted && !highlighted.empty(),
              "leaving for another input method keeps the word", t.client.text);

        t = Typist();
        t.type("slm");
        t.composer->forget();
        check(!t.composer->composing() && t.client.text.empty(), "forget drops the word");
    }

    {   // learning: a picked word survives a restart; off, it does not
        auto user = scratch() / "user";
        std::string chosen;
        {
            Typist t({}, user);
            t.type("salam");
            chosen = t.choice(1);
            t.key(FcitxKey_Down);
            t.key(FcitxKey_space);
        }   // closing the core writes the journal
        Typist after({}, user);
        after.type("salam");
        check(after.choice(0) == chosen, "a picked word survives a restart", after.choice(0) + " vs " + chosen);

        auto user2 = scratch() / "user";
        {
            Settings off;
            off.learning = false;
            Typist t(off, user2);
            t.type("salam");
            t.key(FcitxKey_Down);
            t.key(FcitxKey_space);
        }
        Typist fresh({}, user2);
        fresh.type("salam");
        check(fresh.choice(0) != chosen, "with auto-learn off nothing is learned", fresh.choice(0));
    }

    {   // the default word list
        auto dir = scratch();
        std::ofstream(dir / "words.tsv") << "latin\tarabic\tkind\tdialects\n9dim\tقديم\tword\tMAG\nblablaz\tبلابلاز\tname\tall\n";
        Typist plain;
        plain.type("9dim");
        std::string own = plain.choice(0);
        Typist t({}, dir / "user", (dir / "words.tsv").string());
        t.type("9dim");
        check(t.choice(0) == "قديم" && own != "قديم", "a listed word comes first in Darija", t.choice(0));
        t.key(FcitxKey_Escape);
        t.type("blablaz");
        check(t.choice(0) == "بلابلاز", "a listed name comes first");

        Settings standard;
        standard.dialect = Dialect::Standard;
        Typist s(standard, dir / "user2", (dir / "words.tsv").string());
        s.type("9dim");
        check(s.choice(0) != "قديم", "a Darija row does not apply in standard Arabic", s.choice(0));
    }

    std::printf("composer_test: %d passed, %d failed\n", passed, failed);
    return failed == 0 ? 0 : 1;
}
