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
    // The key of the word in the core (for corrections), and its rank in the list.
    std::string key;
    int rank = 0;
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
    // Typing ended in the text field: the votes that waited for a correction are written.
    void settle();
    // The list of the word being typed now.
    CandidateList current();
    void setDialect(unsigned dialect);
    void setLearning(bool on);
    void flush();

    // The word again as its list, with the choice that was made (Backspace after a commit).
    CandidateList reopen(const std::string &latin, int rank);
    // A word that was reopened or deleted right after it was typed: its pending vote is cancelled.
    void cancelWeak(const std::string &key, const std::string &word);
    // The user replaced `wrong` by `final` for this key: learn it.
    void correct(const std::string &key, const std::string &wrong, const std::string &final);
    // Letters for 1-2 Latin characters typed inside an Arabic word (pos 0 start, 1 middle, 2 end).
    std::vector<std::string> letters(const std::string &latin, int pos);

private:
    Kanmli *kn_ = nullptr;
};

}  // namespace kanmli
