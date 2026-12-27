// Types keys into the Kanmli addon through the Fcitx5 test frontend and checks what it commits.
// Needs the model: build/testdata links to models/type3arabi.dat (scripts/fetch-model.sh).
#include <clocale>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <memory>
#include <fstream>
#include <sstream>
#include <string>
#include <fcitx-config/iniparser.h>
#include <fcitx-utils/event.h>
#include <fcitx-utils/eventdispatcher.h>
#include <fcitx-utils/key.h>
#include <fcitx-utils/keysym.h>
#include <fcitx-utils/log.h>
#include <fcitx-utils/macros.h>
#include <fcitx-utils/testing.h>
#include <fcitx/addonmanager.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputmethodgroup.h>
#include <fcitx/inputmethodmanager.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <testfrontend_public.h>

using namespace fcitx;

#define CHECK(cond)                                                                      \
    do {                                                                                 \
        if (!(cond)) {                                                                   \
            std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);         \
            std::exit(1);                                                                \
        }                                                                                \
    } while (0)

namespace {

// The timers of the last checks: a timer stops when its handle is dropped.
std::unique_ptr<EventSourceTime> firstTimer, secondTimer;

AddonInstance *frontend;
ICUUID uuid;
InputContext *ic;
Instance *instance;

// Press and release the keys of `text`; returns whether the last key was used by the input method.
bool type(const std::string &text) {
    bool used = false;
    for (char c : text) {
        Key key(Key::keySymFromUnicode(static_cast<unsigned char>(c)));
        used = frontend->call<ITestFrontend::sendKeyEvent>(uuid, key, false);
        frontend->call<ITestFrontend::sendKeyEvent>(uuid, key, true);
    }
    return used;
}

bool press(const Key &key) {
    bool used = frontend->call<ITestFrontend::sendKeyEvent>(uuid, key, false);
    frontend->call<ITestFrontend::sendKeyEvent>(uuid, key, true);
    return used;
}

std::string preedit() { return ic->inputPanel().clientPreedit().toString(); }

const CandidateList *candidates() { return ic->inputPanel().candidateList().get(); }

std::string candidate(int i) { return candidates()->candidate(i).text().toString(); }

int total() { return candidates()->toBulk()->totalSize(); }

std::string candidateFromAll(int i) { return candidates()->toBulk()->candidateFromAll(i).text().toString(); }

// Each test starts with nothing being typed.
void settle() {
    press(Key(FcitxKey_Escape));
    CHECK(preedit().empty());
}

void run(Instance &inst) {
    instance = &inst;
    frontend = instance->addonManager().addon("testfrontend");
    CHECK(frontend);
    uuid = frontend->call<ITestFrontend::createInputContext>("testapp");
    ic = instance->inputContextManager().findByUUID(uuid);
    CHECK(ic);
    ic->setCapabilityFlags(CapabilityFlag::Preedit);   // like most apps: the preedit is in the text
    ic->focusIn();
    CHECK(instance->currentInputMethod() == "kanmli");

    // The word list: slm is سلام. Space commits the word and a space.
    CHECK(type("slm"));
    CHECK(preedit() == "slm");
    CHECK(candidates() && candidates()->size() > 0 && candidates()->size() <= 5);
    CHECK(candidate(0) == "سلام");
    frontend->call<ITestFrontend::pushCommitExpectation>("سلام ");
    CHECK(press(Key(FcitxKey_space)));
    CHECK(preedit().empty());

    // Darija words. Enter commits the word without a space.
    type("labas");
    frontend->call<ITestFrontend::pushCommitExpectation>("لاباس");
    CHECK(press(Key(FcitxKey_Return)));
    type("bghit");
    frontend->call<ITestFrontend::pushCommitExpectation>("بغيت ");
    press(Key(FcitxKey_space));

    // Escape commits the Latin text as typed.
    type("bghit");
    frontend->call<ITestFrontend::pushCommitExpectation>("bghit");
    CHECK(press(Key(FcitxKey_Escape)));

    // Shift+Space commits the Latin text and a space.
    type("labas");
    frontend->call<ITestFrontend::pushCommitExpectation>("labas ");
    CHECK(press(Key(FcitxKey_space, KeyState::Shift)));

    // Backspace removes a letter.
    type("slmx");
    CHECK(preedit() == "slmx");
    CHECK(press(Key(FcitxKey_BackSpace)));
    CHECK(preedit() == "slm");
    frontend->call<ITestFrontend::pushCommitExpectation>("سلام ");
    press(Key(FcitxKey_space));

    // The arrow keys move the highlight; Space then picks it.
    type("salam");
    CHECK(candidates()->size() >= 2);
    std::string second = candidate(1);
    std::string first;
    CHECK(press(Key(FcitxKey_Down)));
    frontend->call<ITestFrontend::pushCommitExpectation>(second + " ");
    press(Key(FcitxKey_space));

    // Shift+Tab moves the highlight back.
    type("salam");
    first = candidate(0);
    CHECK(press(Key(FcitxKey_Tab)));
    CHECK(press(Key(FcitxKey_Tab, KeyState::Shift)));
    frontend->call<ITestFrontend::pushCommitExpectation>(first + " ");
    press(Key(FcitxKey_space));

    // Past five choices, the next page is shown and Alt+1 takes its first word.
    type("salam");
    CHECK(total() > 5);
    std::string sixth = candidateFromAll(5);
    CHECK(press(Key(FcitxKey_Page_Down)));
    CHECK(candidate(0) == sixth);
    frontend->call<ITestFrontend::pushCommitExpectation>(sixth + " ");
    CHECK(press(Key(FcitxKey_1, KeyState::Alt)));

    // Alt+9 is not a choice: the word is kept and the app has the key.
    type("slm");
    frontend->call<ITestFrontend::pushCommitExpectation>("سلام");
    CHECK(!press(Key(FcitxKey_9, KeyState::Alt)));
    CHECK(preedit().empty());

    // Alt+2 picks the second candidate of the page.
    type("salam");
    second = candidate(1);
    frontend->call<ITestFrontend::pushCommitExpectation>(second + " ");
    CHECK(press(Key(FcitxKey_2, KeyState::Alt)));
    CHECK(preedit().empty());

    // Punctuation commits the word, then comes out as Arabic punctuation.
    type("slm");
    frontend->call<ITestFrontend::pushCommitExpectation>("سلام");
    frontend->call<ITestFrontend::pushCommitExpectation>("،");
    CHECK(press(Key(FcitxKey_comma)));
    // After an Arabic word, a comma with nothing being typed is Arabic too.
    frontend->call<ITestFrontend::pushCommitExpectation>("؟");
    CHECK(press(Key(FcitxKey_question, KeyState::Shift)));

    // Keys that are not for the input method pass through.
    CHECK(!press(Key(FcitxKey_space)));
    CHECK(!press(Key(FcitxKey_a, KeyState::Ctrl)));
    CHECK(!press(Key(FcitxKey_Return)));
    // A shortcut while typing keeps the word and passes the key on.
    type("slm");
    frontend->call<ITestFrontend::pushCommitExpectation>("سلام");
    CHECK(!press(Key(FcitxKey_c, KeyState::Ctrl)));
    CHECK(preedit().empty());

    // The learned words go to the user folder.
    const char *home = std::getenv("KANMLI_HOME");
    CHECK(home && std::filesystem::is_directory(std::string(home) + "/user"));

    // A modifier pressed after Ctrl keeps the word open.
    type("slm");
    CHECK(!press(Key(FcitxKey_Shift_L, KeyState::Ctrl)));
    CHECK(!preedit().empty());
    frontend->call<ITestFrontend::pushCommitExpectation>("\xd8\xb3\xd9\x84\xd8\xa7\xd9\x85 ");
    press(Key(FcitxKey_space));

    // A reset while idle forgets the last Arabic word: "," stays a plain comma.
    type("slm");
    frontend->call<ITestFrontend::pushCommitExpectation>("\xd8\xb3\xd9\x84\xd8\xa7\xd9\x85 ");
    press(Key(FcitxKey_space));
    ic->reset();
    CHECK(!press(Key(FcitxKey_comma)));

    // The user turns the page with the mouse: Space then takes the first word of the shown page.
    type("salam");
    {
        auto *pageable = dynamic_cast<PageableCandidateList *>(ic->inputPanel().candidateList().get());
        CHECK(pageable && total() > 5);
        pageable->setPage(1);
        std::string shown = candidateFromAll(5);
        frontend->call<ITestFrontend::pushCommitExpectation>(shown + " ");
        press(Key(FcitxKey_space));
    }

    // Lock keys and AltGr do not end the word.
    type("slm");
    CHECK(!press(Key(FcitxKey_Caps_Lock)));
    CHECK(!preedit().empty());
    frontend->call<ITestFrontend::pushCommitExpectation>("\xd8\xb3\xd9\x84\xd8\xa7\xd9\x85 ");
    press(Key(FcitxKey_space));

    // Switching to another input method keeps the highlighted word.
    type("slm");
    frontend->call<ITestFrontend::pushCommitExpectation>("\xd8\xb3\xd9\x84\xd8\xa7\xd9\x85");
    instance->setCurrentInputMethod(ic, "testim", false);
    CHECK(preedit().empty());
    instance->setCurrentInputMethod(ic, "kanmli", false);

    // Ctrl+Shift+D between words: a toast in the window, and the choice is kept in the settings file.
    CHECK(press(Key(FcitxKey_d, KeyState::Ctrl_Shift)));
    CHECK(ic->inputPanel().auxUp().toString().find("Standard") != std::string::npos);
    // (The test environment of Fcitx5 has no user folder, so the file itself is not written here.)
    RawConfig current;
    instance->addonManager().addon("kanmli")->getConfig()->save(current);
    std::ostringstream saved;
    writeAsIni(current, saved);
    CHECK(saved.str().find("Dialect=Standard") != std::string::npos);
    CHECK(saved.str().find("PreviousDialect=Darija") != std::string::npos);
    CHECK(saved.str().find("AutoLearn=True") != std::string::npos);
    // The window of an open word names the dialect.
    type("ila");
    CHECK(ic->inputPanel().auxDown().toString().find("Standard") != std::string::npos);
    // The settings page (fcitx5-configtool) changes the dialect while the word is open.
    RawConfig raw;
    raw.setValueByPath("Dialect", "Egyptian");
    instance->addonManager().addon("kanmli")->setConfig(raw);
    CHECK(ic->inputPanel().auxDown().toString().find("Egyptian") != std::string::npos);
    frontend->call<ITestFrontend::pushCommitExpectation>("ila");
    press(Key(FcitxKey_Escape));
    // Back to Darija for the next tests.
    RawConfig back;
    back.setValueByPath("Dialect", "Darija");
    instance->addonManager().addon("kanmli")->setConfig(back);
    CHECK(preedit().empty());

    // Debug on: the log has the kind of each key, never the letters.
    RawConfig debugOn;
    debugOn.setValueByPath("Debug", "True");
    instance->addonManager().addon("kanmli")->setConfig(debugOn);
    type("q");
    press(Key(FcitxKey_Down));
    frontend->call<ITestFrontend::pushCommitExpectation>("q");
    press(Key(FcitxKey_Escape));
    RawConfig debugOff;
    debugOff.setValueByPath("Debug", "False");
    instance->addonManager().addon("kanmli")->setConfig(debugOff);
    std::ifstream logFile(std::string(std::getenv("KANMLI_HOME")) + "/kanmli.log");
    std::stringstream logged;
    logged << logFile.rdbuf();
    CHECK(logged.str().find("char used composing") != std::string::npos);
    CHECK(logged.str().find("Down used composing") != std::string::npos);
    CHECK(logged.str().find('q') == std::string::npos);

    // Focus moves to another window while a word is open: Fcitx5 commits the Latin text as typed
    // (once; the addon adds nothing), and the second window starts clean.
    type("slm");
    frontend->call<ITestFrontend::pushCommitExpectation>("slm");
    ic->focusOut();
    CHECK(preedit().empty());
    ICUUID uuid2 = frontend->call<ITestFrontend::createInputContext>("testapp2");
    InputContext *ic2 = instance->inputContextManager().findByUUID(uuid2);
    CHECK(ic2);
    ic2->setCapabilityFlags(CapabilityFlag::Preedit);
    ic2->focusIn();
    CHECK(!frontend->call<ITestFrontend::sendKeyEvent>(uuid2, Key(FcitxKey_comma), false));   // not Arabic: a new window
    frontend->call<ITestFrontend::sendKeyEvent>(uuid2, Key(FcitxKey_comma), true);
    frontend->call<ITestFrontend::destroyInputContext>(uuid2);

    // Backspace after a word, twice: the word comes back as Latin, when the app tells its text.
    ic->setCapabilityFlags(CapabilityFlags{CapabilityFlag::Preedit, CapabilityFlag::SurroundingText});
    ic->focusIn();
    frontend->call<ITestFrontend::pushCommitExpectation>("\xd8\xb3\xd9\x84\xd8\xa7\xd9\x85 ");
    type("slm ");
    CHECK(!press(Key(FcitxKey_BackSpace)));   // the app deletes the space
    ic->surroundingText().setText("\xd8\xb3\xd9\x84\xd8\xa7\xd9\x85", 4, 4);
    CHECK(press(Key(FcitxKey_BackSpace)));
    CHECK(preedit() == "slm");
    frontend->call<ITestFrontend::pushCommitExpectation>("slm");
    press(Key(FcitxKey_Escape));
    // An app that does not tell its text: Backspace is the app's. (Esc kept the Latin text of this word:
    // it is now the first proposal, so no choice of the list is highlighted and Space keeps it.)
    ic->setCapabilityFlags(CapabilityFlag::Preedit);
    type("slm");
    CHECK(candidates()->cursorIndex() == -1);
    frontend->call<ITestFrontend::pushCommitExpectation>("slm ");
    type(" ");
    CHECK(!press(Key(FcitxKey_BackSpace)));
    CHECK(!press(Key(FcitxKey_BackSpace)));
    CHECK(preedit().empty());
    // AZERTY: the key at the place of 2 gives 2.
    CHECK(frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_eacute, KeyStates{}, 11), false));
    frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_eacute, KeyStates{}, 11), true);
    CHECK(preedit() == "2");
    frontend->call<ITestFrontend::pushCommitExpectation>("2");
    press(Key(FcitxKey_Escape));
    // Shift+5 and Shift+2 on AZERTY: the layout gives the digit, Kanmli the other character.
    frontend->call<ITestFrontend::pushCommitExpectation>("(");
    CHECK(frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_5, KeyState::Shift, 14), false));
    frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_5, KeyState::Shift, 14), true);
    CHECK(preedit().empty());
    CHECK(frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_2, KeyState::Shift, 11), false));
    frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_2, KeyState::Shift, 11), true);
    CHECK(preedit() == "é");
    frontend->call<ITestFrontend::pushCommitExpectation>("é");
    press(Key(FcitxKey_Escape));
    // Shift+2 (@) and AltGr+2 are not the digit: Fcitx5 removes Shift and AltGr from the key it gives.
    CHECK(!frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_at, KeyState::Shift, 11), false));
    frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_at, KeyState::Shift, 11), true);
    CHECK(preedit().empty());
    CHECK(!frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_asciitilde, KeyState::Mod5, 11), false));
    frontend->call<ITestFrontend::sendKeyEvent>(uuid, Key(FcitxKey_asciitilde, KeyState::Mod5, 11), true);
    CHECK(preedit().empty());

    // A settings page that sends only one option must not reset the others.
    RawConfig egypt;
    egypt.setValueByPath("Dialect", "Egyptian");
    egypt.setValueByPath("AutoLearn", "False");
    instance->addonManager().addon("kanmli")->setConfig(egypt);
    RawConfig onlyDebug;
    onlyDebug.setValueByPath("Debug", "False");
    instance->addonManager().addon("kanmli")->setConfig(onlyDebug);
    RawConfig kept;
    instance->addonManager().addon("kanmli")->getConfig()->save(kept);
    std::ostringstream keptText;
    writeAsIni(kept, keptText);
    CHECK(keptText.str().find("Dialect=Egyptian") != std::string::npos);
    CHECK(keptText.str().find("PreviousDialect=Darija") != std::string::npos);
    CHECK(keptText.str().find("AutoLearn=False") != std::string::npos);
    RawConfig reset;
    reset.setValueByPath("Dialect", "Darija");
    reset.setValueByPath("AutoLearn", "True");
    instance->addonManager().addon("kanmli")->setConfig(reset);

    // A changed option other than the dialect keeps the highlighted choice of an open word.
    ic->focusIn();
    type("salam");
    press(Key(FcitxKey_Down));
    std::string highlighted = candidate(1);
    RawConfig learnOff;
    learnOff.setValueByPath("AutoLearn", "False");
    instance->addonManager().addon("kanmli")->setConfig(learnOff);
    frontend->call<ITestFrontend::pushCommitExpectation>(highlighted + " ");
    press(Key(FcitxKey_space));
    RawConfig learnOn;
    learnOn.setValueByPath("AutoLearn", "True");
    instance->addonManager().addon("kanmli")->setConfig(learnOn);

    // A toast that names the old dialect goes away when the settings page changes the dialect.
    CHECK(press(Key(FcitxKey_d, KeyState::Ctrl_Shift)));
    CHECK(!ic->inputPanel().auxUp().empty());
    // Another option does not touch the toast; a new dialect clears it.
    RawConfig sameDialect;
    sameDialect.setValueByPath("Debug", "False");
    instance->addonManager().addon("kanmli")->setConfig(sameDialect);
    CHECK(!ic->inputPanel().auxUp().empty());
    RawConfig toEgypt;
    toEgypt.setValueByPath("Dialect", "Levantine");
    instance->addonManager().addon("kanmli")->setConfig(toEgypt);
    CHECK(ic->inputPanel().auxUp().empty());
    RawConfig toDarija;
    toDarija.setValueByPath("Dialect", "Darija");
    instance->addonManager().addon("kanmli")->setConfig(toDarija);

    // The toast belongs to its window: another input method, or a word in another window, clears it.
    CHECK(press(Key(FcitxKey_d, KeyState::Ctrl_Shift)));
    CHECK(!ic->inputPanel().auxUp().empty());
    instance->setCurrentInputMethod(ic, "testim", false);
    CHECK(ic->inputPanel().auxUp().empty());
    instance->setCurrentInputMethod(ic, "kanmli", false);
    CHECK(press(Key(FcitxKey_d, KeyState::Ctrl_Shift)));
    CHECK(!ic->inputPanel().auxUp().empty());
    ICUUID uuid3 = frontend->call<ITestFrontend::createInputContext>("testapp3");
    InputContext *ic3 = instance->inputContextManager().findByUUID(uuid3);
    CHECK(ic3);
    ic3->setCapabilityFlags(CapabilityFlag::Preedit);
    ic3->focusIn();   // (the first window is not told: a window that is not focused out, as in some apps)
    for (char c : std::string("slm")) {
        Key key(Key::keySymFromUnicode(static_cast<unsigned char>(c)));
        frontend->call<ITestFrontend::sendKeyEvent>(uuid3, key, false);
        frontend->call<ITestFrontend::sendKeyEvent>(uuid3, key, true);
    }
    CHECK(ic->inputPanel().auxUp().empty());
    CHECK(!ic3->inputPanel().clientPreedit().toString().empty());
    // After the time of a toast: the word in the other window stays, and a toast alone goes away.
    firstTimer = instance->eventLoop().addTimeEvent(
        CLOCK_MONOTONIC, fcitx::now(CLOCK_MONOTONIC) + 2000000, 0, [uuid3](EventSourceTime *, uint64_t) {
            InputContext *other = instance->inputContextManager().findByUUID(uuid3);
            CHECK(other && !other->inputPanel().clientPreedit().toString().empty());
            frontend->call<ITestFrontend::pushCommitExpectation>("slm");
            frontend->call<ITestFrontend::sendKeyEvent>(uuid3, Key(FcitxKey_Escape), false);
            frontend->call<ITestFrontend::sendKeyEvent>(uuid3, Key(FcitxKey_Escape), true);
            CHECK(other->inputPanel().clientPreedit().toString().empty());
            frontend->call<ITestFrontend::sendKeyEvent>(uuid3, Key(FcitxKey_d, KeyState::Ctrl_Shift), false);
            frontend->call<ITestFrontend::sendKeyEvent>(uuid3, Key(FcitxKey_d, KeyState::Ctrl_Shift), true);
            CHECK(!other->inputPanel().auxUp().empty());
            secondTimer = instance->eventLoop().addTimeEvent(
                CLOCK_MONOTONIC, fcitx::now(CLOCK_MONOTONIC) + 2000000, 0, [uuid3](EventSourceTime *, uint64_t) {
                    InputContext *last = instance->inputContextManager().findByUUID(uuid3);
                    CHECK(last && last->inputPanel().auxUp().empty());
                    instance->exit();
                    return false;
                });
            return false;
        });
}

}  // namespace

int main() {
    // Learning changes the order of words, so each run starts with an empty user folder.
    const char *home = std::getenv("KANMLI_HOME");
    CHECK(home && *home);
    std::filesystem::remove_all(home);
    // The settings file of Kanmli (dialect, auto-learn) is in the build folder too.
    const char *conf = std::getenv("XDG_CONFIG_HOME");
    CHECK(conf && *conf);
    std::filesystem::remove_all(conf);
    // JSON numbers must not depend on the locale (a comma-decimal locale, when installed).
    for (const char *l : {"de_DE.UTF-8", "fr_FR.UTF-8"}) std::setlocale(LC_NUMERIC, l);
    // The addon and its config come from the build folder; the test frontend from Fcitx5
    // (setupTestingEnvironment adds its folders after these).
    setupTestingEnvironment(KANMLI_BUILD_DIR, {"."}, {"testing"});
    char arg0[] = "addon_test";
    char arg1[] = "--disable=all";
    char arg2[] = "--enable=testfrontend,testim,kanmli";
    char *argv[] = {arg0, arg1, arg2};
    Instance instance(FCITX_ARRAY_SIZE(argv), argv);
    instance.addonManager().registerDefaultLoader(nullptr);

    instance.eventDispatcher().schedule([&instance]() {
        // Fcitx5 builds its own group at start, so the group is set once it runs.
        InputMethodGroup group("Default");
        group.inputMethodList().emplace_back("kanmli");
        group.inputMethodList().emplace_back("testim");
        group.setDefaultInputMethod("kanmli");
        instance.inputMethodManager().setGroup(group);
        // The last checks wait for the toast timer; they end the test.
        run(instance);
    });
    instance.exec();
    std::puts("addon_test: ok");
    return 0;
}
