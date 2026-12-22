#include "core.h"

#include <cstdlib>
#include <ctime>
#include <filesystem>

#include "json.h"

namespace kanmli {

namespace {

std::string env(const char *name) {
    const char *v = std::getenv(name);
    return v ? v : "";
}

CandidateList toList(const char *json) {
    CandidateList list;
    if (!json) return list;
    Json j = JsonParser::parse(json);
    list.raw = j.str("raw");
    list.dialect = j.str("dialect");
    // A reply that is not a list (an error) is not accepted.
    list.accepted = j.at("accepted").type == Json::Bool && j.flag("accepted");
    list.sel = j.integer("sel");
    for (const Json &i : j.at("items").array) {
        if (i.str("k") != "RawLatin") list.choiceIndex.push_back(static_cast<int>(list.items.size()));
        list.items.push_back({i.str("t"), i.str("k")});
    }
    return list;
}

}  // namespace

Paths defaultPaths() {
    std::string data = env("KANMLI_DATA");
    if (data.empty()) data = KANMLI_DATA_DIR;
    std::string home = env("KANMLI_HOME");
    if (home.empty()) {
        std::string xdg = env("XDG_DATA_HOME");
        if (xdg.empty()) xdg = env("HOME") + "/.local/share";
        home = xdg + "/kanmli";
    }
    return {data + "/type3arabi.dat", data + "/default-words.tsv", home + "/user"};
}

char32_t arabicPunct(char32_t ch) { return kanmli_arabic_punct(static_cast<uint32_t>(ch)); }

Core::Core(const Paths &paths) {
    std::error_code ec;
    std::filesystem::create_directories(paths.userDir, ec);
    kn_ = kanmli_open(paths.model.c_str(), paths.userDir.c_str());
    if (!kn_) return;
    kanmli_set_default_words(kn_, paths.words.c_str());
    kanmli_set_learning(kn_, true);
    std::time_t now = std::time(nullptr);
    std::tm local{};
    localtime_r(&now, &local);
    kanmli_set_utc_offset(kn_, static_cast<int32_t>(local.tm_gmtoff));
}

Core::~Core() {
    if (kn_) kanmli_close(kn_);
}

CandidateList Core::push(char32_t ch) {
    return kn_ ? toList(kanmli_push(kn_, static_cast<uint32_t>(ch))) : CandidateList{};
}

CandidateList Core::pop() { return kn_ ? toList(kanmli_pop(kn_)) : CandidateList{}; }

CommitResult Core::commit(int index, unsigned how) {
    CommitResult r;
    if (!kn_) return r;
    const char *json = kanmli_commit(kn_, static_cast<uint32_t>(index < 0 ? 0 : index), how);
    if (!json) return r;
    Json j = JsonParser::parse(json);
    r.text = j.str("t");
    r.space = j.flag("space");
    r.latin = j.str("latin");
    r.arabic = j.flag("arabic");
    r.kind = j.str("kind");
    return r;
}

void Core::reset() {
    if (kn_) kanmli_reset(kn_);
}

void Core::clearContext() {
    if (kn_) kanmli_clear_context(kn_);
}

CandidateList Core::current() { return kn_ ? toList(kanmli_list(kn_)) : CandidateList{}; }

void Core::setLearning(bool on) {
    if (kn_) kanmli_set_learning(kn_, on);
}

void Core::setDialect(unsigned dialect) {
    if (kn_) kanmli_set_dialect(kn_, dialect);
}

void Core::flush() {
    if (kn_) kanmli_flush(kn_, 500);
}

}  // namespace kanmli
