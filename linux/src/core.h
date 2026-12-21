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
    bool accepted = true;
    int sel = 0;
    std::vector<Item> items;   // the raw Latin text is the last item

    bool empty() const { return items.empty(); }
    // The choices to show: all items except the raw Latin one.
    size_t choices() const { return items.empty() ? 0 : items.size() - 1; }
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
    void setDialect(unsigned dialect);
    void flush();

private:
    Kanmli *kn_ = nullptr;
};

}  // namespace kanmli
