// Unit tests of the typing rules, with a mock text field instead of Fcitx5 (ported from app/Tests/main.swift,
// US QWERTY only). Needs the model: $KANMLI_DATA/type3arabi.dat.
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <memory>
#include <string>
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

    void *id() const override { return const_cast<MockClient *>(this); }
    void commit(const std::string &utf8) override { text += utf8; }
    void show(const CandidateList &, int, const std::string &f) override {
        visible = true;
        footer = f;
    }
    void hide() override { visible = false; }
    void toast(const std::string &t) override { lastToast = t; }
    int shownPage() const override { return page; }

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

std::filesystem::path scratch() {
    static int n = 0;
    auto p = std::filesystem::temp_directory_path() / ("kanmli-composer-test-" + std::to_string(getpid()) + "-" + std::to_string(n++));
    std::filesystem::remove_all(p);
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
    void press(const Key &k) {
        if (!composer->key(client, k)) client.host(k);
    }
    void key(KeySym sym, KeyStates mods = KeyStates{}) { press(Key(sym, mods)); }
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
        t3.composer->configure(changed);
        check(t3.list().dialect == "MSA" && t3.list().raw == "ila", "a new dialect from the config ranks the open word again");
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
        check(!t.composer->composing() && t.client.text.rfind(highlighted, 0) == 0 && !highlighted.empty(),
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
