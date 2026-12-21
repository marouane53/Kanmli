// A small JSON reader for the strings that core/src/lib.rs writes: objects, arrays, strings, numbers,
// true and false. It is not a general parser. Bad input gives an empty value, never a crash.
#pragma once

#include <charconv>
#include <cstdlib>
#include <map>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace kanmli {

struct Json {
    enum Type { Null, Bool, Number, String, Array, Object };
    Type type = Null;
    bool boolean = false;
    double number = 0;
    std::string string;
    std::vector<Json> array;
    std::map<std::string, Json> object;

    // The member `key` of an object, or an empty value.
    const Json &at(const std::string &key) const {
        static const Json none;
        auto it = object.find(key);
        return it == object.end() ? none : it->second;
    }
    std::string str(const std::string &key) const { return at(key).string; }
    bool flag(const std::string &key) const { return at(key).boolean; }
    int integer(const std::string &key) const { return static_cast<int>(at(key).number); }
};

class JsonParser {
public:
    static Json parse(std::string_view text) {
        JsonParser p(text);
        Json v = p.value(0);
        return p.ok_ ? v : Json{};
    }

private:
    explicit JsonParser(std::string_view t) : s_(t) {}

    std::string_view s_;
    size_t i_ = 0;
    bool ok_ = true;

    void space() {
        while (i_ < s_.size() && (s_[i_] == ' ' || s_[i_] == '\n' || s_[i_] == '\t' || s_[i_] == '\r')) i_++;
    }
    bool eat(char c) {
        space();
        if (i_ < s_.size() && s_[i_] == c) {
            i_++;
            return true;
        }
        return false;
    }
    bool word(std::string_view w) {
        if (s_.substr(i_, w.size()) != w) return false;
        i_ += w.size();
        return true;
    }

    static void utf8(std::string &out, unsigned c) {
        if (c < 0x80) {
            out += static_cast<char>(c);
        } else if (c < 0x800) {
            out += static_cast<char>(0xC0 | (c >> 6));
            out += static_cast<char>(0x80 | (c & 0x3F));
        } else {
            out += static_cast<char>(0xE0 | (c >> 12));
            out += static_cast<char>(0x80 | ((c >> 6) & 0x3F));
            out += static_cast<char>(0x80 | (c & 0x3F));
        }
    }

    std::string text() {
        std::string out;
        if (!eat('"')) {
            ok_ = false;
            return out;
        }
        while (i_ < s_.size() && s_[i_] != '"') {
            char c = s_[i_++];
            if (c != '\\') {
                out += c;
                continue;
            }
            if (i_ >= s_.size()) break;
            char e = s_[i_++];
            switch (e) {
            case 'n': out += '\n'; break;
            case 't': out += '\t'; break;
            case 'r': out += '\r'; break;
            case 'b': out += '\b'; break;
            case 'f': out += '\f'; break;
            case 'u': {
                // The core writes \u only for control characters (below 0x20).
                if (i_ + 4 > s_.size()) {
                    ok_ = false;
                    return out;
                }
                utf8(out, static_cast<unsigned>(std::strtoul(std::string(s_.substr(i_, 4)).c_str(), nullptr, 16)));
                i_ += 4;
                break;
            }
            default: out += e; break;
            }
        }
        if (i_ >= s_.size()) {
            ok_ = false;
            return out;
        }
        i_++;   // the closing quote
        return out;
    }

    Json value(int depth) {
        Json v;
        space();
        if (depth > 8 || i_ >= s_.size()) {
            ok_ = false;
            return v;
        }
        char c = s_[i_];
        if (c == '"') {
            v.type = Json::String;
            v.string = text();
        } else if (c == '{') {
            i_++;
            v.type = Json::Object;
            if (!eat('}')) {
                do {
                    std::string k = text();
                    if (!eat(':')) {
                        ok_ = false;
                        return v;
                    }
                    v.object[k] = value(depth + 1);
                } while (ok_ && eat(','));
                if (!eat('}')) ok_ = false;
            }
        } else if (c == '[') {
            i_++;
            v.type = Json::Array;
            if (!eat(']')) {
                do {
                    v.array.push_back(value(depth + 1));
                } while (ok_ && eat(','));
                if (!eat(']')) ok_ = false;
            }
        } else if (word("true")) {
            v.type = Json::Bool;
            v.boolean = true;
        } else if (word("false")) {
            v.type = Json::Bool;
        } else if (word("null")) {
        } else {
            // from_chars ignores the locale; strtod would read "0," as a number in a comma locale.
            const char *b = s_.data() + i_;
            auto r = std::from_chars(b, s_.data() + s_.size(), v.number);
            if (r.ec != std::errc()) {
                ok_ = false;
                return v;
            }
            v.type = Json::Number;
            i_ += static_cast<size_t>(r.ptr - b);
        }
        return v;
    }
};

}  // namespace kanmli
