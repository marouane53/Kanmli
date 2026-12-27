// kanmli-ctl: look at and change what Kanmli learned (the macOS menu items, as commands).
#include <cmath>
#include <cstdlib>
#include <ctime>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <algorithm>
#include <string>
#include <vector>

#include "core.h"
#include "json.h"

namespace {

const char *kUsage =
    "usage: kanmli-ctl <command>\n"
    "  recent [N]             the last N learned words (default 10)\n"
    "  score [DAYS]           how often the first choice was right (default 7 days)\n"
    "  export FILE            write what was learned to FILE\n"
    "  import FILE            add what FILE has to what was learned\n"
    "  forget LATIN [WORD]    forget one learned word (no WORD: forget the Latin text kept as typed)\n"
    "  forget-all             forget everything that was learned\n"
    "Changing commands stop if Fcitx5 is running (it holds the learned words); add --force to go on.\n"
    "While Fcitx5 runs, recent, score and export show the words as they were when the command started.\n";

// A positive number, or 0 if `text` is not one.
unsigned positive(const std::string &text) {
    char *end = nullptr;
    long v = std::strtol(text.c_str(), &end, 10);
    return (end && *end == '\0' && !text.empty() && v > 0 && v < 100000) ? static_cast<unsigned>(v) : 0;
}

// Is a process called fcitx5 running?
bool fcitxRuns() {
    std::error_code ec;
    for (const auto &entry : std::filesystem::directory_iterator("/proc", ec)) {
        std::ifstream comm(entry.path() / "comm");
        std::string name;
        if (comm && std::getline(comm, name) && name == "fcitx5") return true;
    }
    return false;
}

}  // namespace

int main(int argc, char **argv) {
    bool force = false;
    std::vector<std::string> args;
    for (int i = 1; i < argc; i++) {
        if (std::strcmp(argv[i], "--force") == 0) {
            force = true;
        } else {
            args.push_back(argv[i]);
        }
    }
    if (args.empty() || args[0] == "-h" || args[0] == "--help") {
        std::fputs(kUsage, args.empty() ? stderr : stdout);
        return args.empty() ? 2 : 0;
    }
    const std::string &cmd = args[0];
    const bool changes = cmd == "import" || cmd == "forget" || cmd == "forget-all";
    if (cmd != "recent" && cmd != "score" && cmd != "export" && !changes) {
        std::fputs(kUsage, stderr);
        return 2;
    }
    if ((cmd == "recent" || cmd == "score") && args.size() > 2) {
        std::fputs(kUsage, stderr);
        return 2;
    }
    if ((cmd == "recent" || cmd == "score") && args.size() == 2 && positive(args[1]) == 0) {
        std::fprintf(stderr, "kanmli-ctl: %s needs a number above 0\n", cmd.c_str());
        return 2;
    }
    if ((cmd == "export" || cmd == "import") && args.size() != 2) {
        std::fputs(kUsage, stderr);
        return 2;
    }
    if (cmd == "forget-all" && args.size() != 1) {
        std::fputs(kUsage, stderr);
        return 2;
    }
    if (cmd == "forget" && (args.size() < 2 || args.size() > 3 || args[1].empty())) {
        std::fputs(kUsage, stderr);
        return 2;
    }

    if (changes && !force && fcitxRuns()) {
        std::fputs("Fcitx5 is running. Stop it first (or use --force), so it does not overwrite the change.\n", stderr);
        return 1;
    }

    kanmli::Paths paths = kanmli::defaultPaths();
    Kanmli *kn = kanmli_open(paths.model.c_str(), paths.userDir.c_str());
    if (!kn) {
        std::fprintf(stderr, "kanmli-ctl: cannot open the model %s\n", paths.model.c_str());
        return 1;
    }
    // The days of the score are local days, as in the addon.
    std::time_t clock = std::time(nullptr);
    std::tm local{};
    localtime_r(&clock, &local);
    kanmli_set_utc_offset(kn, static_cast<int32_t>(local.tm_gmtoff));
    int status = 0;
    std::string done;
    if (cmd == "recent") {
        unsigned n = args.size() > 1 ? positive(args[1]) : 10;
        for (const kanmli::Json &i : kanmli::JsonParser::parse(kanmli_recent(kn, n)).array) {
            std::printf("%s\t%s\n", i.str("latin").c_str(), i.flag("raw") ? "(the Latin text as typed)" : i.str("word").c_str());
        }
    } else if (cmd == "score") {
        unsigned days = args.size() > 1 ? positive(args[1]) : 7;
        kanmli::Json t = kanmli::JsonParser::parse(kanmli_score(kn, days));
        int committed = t.integer("committed"), kept = t.integer("kept");
        if (committed == 0) {
            std::printf("First choice right: no words yet (last %u days)\n", days);
        } else {
            std::printf("First choice right: %ld%% of %d words (last %u days)\n", std::lround(kept * 100.0 / committed), committed, days);
        }
    } else if (cmd == "export") {
        if (kanmli_export(kn, args[1].c_str())) {
            std::printf("Written: %s\n", args[1].c_str());
        } else {
            std::fputs("kanmli-ctl: export failed\n", stderr);
            status = 1;
        }
    } else if (cmd == "import") {
        int added = kanmli_import(kn, args[1].c_str());
        if (added < 0) {
            std::fputs("kanmli-ctl: import failed (is it a Kanmli export?)\n", stderr);
            status = 1;
        } else {
            done = "Added " + std::to_string(added) + " learned words";
        }
    } else if (cmd == "forget-all") {
        kanmli_forget(kn);
        done = "Everything was forgotten";
    } else {
        kanmli_forget_item(kn, args[1].c_str(), args.size() > 2 ? args[2].c_str() : "");
        done = "Forgotten";
    }
    // The success line comes after the flush: it must not say "done" when the disk write failed.
    if (changes && status == 0 && !kanmli_flush(kn, 1000)) {
        std::fputs("kanmli-ctl: the change could not be written to disk\n", stderr);
        status = 1;
    } else if (!done.empty()) {
        std::puts(done.c_str());
    }
    kanmli_close(kn);
    return status;
}
