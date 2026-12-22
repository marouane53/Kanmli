// A C++ wrapper over the C API of the Rust core (core/include/kanmli.h).
#pragma once

#include <memory>
#include <string>
#include <vector>

extern "C" {
#include "kanmli.h"
}

namespace kanmli {

struct Item {
    std::string text;
    std::string kind;
};

// The candidate list for the word being typed.
struct CandidateList {
    std::string raw;
    // The dialect code of the core for this list: MAG, MSA, EGY ... (Automatic: its guess).
    std::string dialect;
    bool accepted = true;
    int sel = 0;
    std::vector<Item> items;
    // The positions in `items` of the choices to show: all items except the raw Latin one.
    // (The core puts it last, or first once you have chosen the Latin text for a word.)
    std::vector<int> choiceIndex;

    bool empty() const { return items.empty(); }
    size_t choices() const { return choiceIndex.size(); }
    const Item &choice(size_t i) const { return items[static_cast<size_t>(choiceIndex[i])]; }
};

struct CommitResult {
    std::string text;
    bool space = false;
    std::string latin;
    bool arabic = false;
    std::string kind;
};

// Where the model, the word list and the learned words are.
struct Paths {
    std::string model;
    std::string words;
    std::string userDir;
};

// $KANMLI_DATA (model and word list) and $KANMLI_HOME (user data), else the installed copy and
// ~/.local/share/kanmli.
Paths defaultPaths();

// , ; ? as Arabic punctuation; other characters stay as they are.
char32_t arabicPunct(char32_t ch);

class Core {
public:
    // Opens the model. ok() is false if that fails.
    explicit Core(const Paths &paths);
    ~Core();
    Core(const Core &) = delete;
    Core &operator=(const Core &) = delete;

    bool ok() const { return kn_ != nullptr; }
    CandidateList push(char32_t ch);
    CandidateList pop();
    CommitResult commit(int index, unsigned how);
    void reset();
    void clearContext();
    // The list of the word being typed now.
    CandidateList current();
    void setDialect(unsigned dialect);
    void setLearning(bool on);
    void flush();

private:
    Kanmli *kn_ = nullptr;
};

}  // namespace kanmli
