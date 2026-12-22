// The dialects of the suggestions and their labels (ported from Engine.swift).
#pragma once

#include <string>

namespace kanmli {

// The values are the KANMLI_* dialects of core/include/kanmli.h.
enum class Dialect { Darija = 0, Standard = 1, Automatic = 2, Egyptian = 3, Levantine = 4, Gulf = 5, Iraqi = 6 };

inline const char *dialectLabel(Dialect d) {
    switch (d) {
    case Dialect::Darija: return "Darija";
    case Dialect::Standard: return "Standard";
    case Dialect::Automatic: return "Automatic";
    case Dialect::Egyptian: return "Egyptian";
    case Dialect::Levantine: return "Levantine";
    case Dialect::Gulf: return "Gulf";
    case Dialect::Iraqi: return "Iraqi";
    }
    return "";
}

inline const char *dialectArabic(Dialect d) {
    switch (d) {
    case Dialect::Darija: return "دارجة";
    case Dialect::Standard: return "فصحى";
    case Dialect::Automatic: return "تلقائي";
    case Dialect::Egyptian: return "مصري";
    case Dialect::Levantine: return "شامي";
    case Dialect::Gulf: return "خليجي";
    case Dialect::Iraqi: return "عراقي";
    }
    return "";
}

// The Arabic name of a dialect code of the core (what Automatic guessed).
inline std::string dialectCodeArabic(const std::string &code) {
    if (code == "MSA") return "فصحى";
    if (code == "LEV") return "شامي";
    if (code == "EGY") return "مصري";
    if (code == "GLF") return "خليجي";
    if (code == "IRQ") return "عراقي";
    if (code == "MAG") return "مغربي";
    return code;
}

// The footer of the candidate window. `code`: the dialect of the list (Automatic shows its guess).
inline std::string dialectFooter(Dialect d, const std::string &code) {
    std::string base = std::string(dialectArabic(d));
    if (d == Dialect::Automatic) base += " (" + dialectCodeArabic(code) + ")";
    return base + " · " + dialectLabel(d);
}

}  // namespace kanmli
