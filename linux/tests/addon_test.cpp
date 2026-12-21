// Types keys into the Kanmli addon through the Fcitx5 test frontend and checks what it commits.
// Needs the model: build/testdata links to models/type3arabi.dat (scripts/fetch-model.sh).
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <string>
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

AddonInstance *frontend;
ICUUID uuid;
InputContext *ic;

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

// Each test starts with nothing being typed.
void settle() {
    press(Key(FcitxKey_Escape));
    CHECK(preedit().empty());
}

void run(Instance &instance) {
    frontend = instance.addonManager().addon("testfrontend");
    CHECK(frontend);
    uuid = frontend->call<ITestFrontend::createInputContext>("testapp");
    ic = instance.inputContextManager().findByUUID(uuid);
    CHECK(ic);
    ic->setCapabilityFlags(CapabilityFlag::Preedit);   // like most apps: the preedit is in the text
    ic->focusIn();
    CHECK(instance.currentInputMethod() == "kanmli");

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
    CHECK(press(Key(FcitxKey_Down)));
    frontend->call<ITestFrontend::pushCommitExpectation>(second + " ");
    press(Key(FcitxKey_space));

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
    settle();
}

}  // namespace

int main() {
    // The addon and its config come from the build folder; the test frontend from Fcitx5.
    setupTestingEnvironment(KANMLI_BUILD_DIR, {"/usr/lib/fcitx5", "."}, {"testing", "/usr/share/fcitx5/testing"});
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
        group.setDefaultInputMethod("kanmli");
        instance.inputMethodManager().setGroup(group);
        run(instance);
        instance.exit();
    });
    instance.exec();
    std::puts("addon_test: ok");
    return 0;
}
