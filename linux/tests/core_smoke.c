// Link check for the Rust core on Linux: type Latin letters, read the Arabic result.
// Usage: core_smoke MODEL DEFAULT_WORDS
#include <stdio.h>
#include <string.h>

#include "kanmli.h"

// Type `latin` (ASCII only), then commit the top candidate with Space. Returns 1 if the result is `want`.
static int check(Kanmli *kn, const char *latin, const char *want) {
    for (const char *p = latin; *p; p++) kanmli_push(kn, (unsigned char)*p);
    const char *json = kanmli_commit(kn, 0, KANMLI_SPACE);
    // The word, the Latin text that arrived and the Space flag, in any key order.
    char want_t[128], want_latin[128];
    int n = snprintf(want_t, sizeof want_t, "\"t\":\"%s\"", want);
    int m = snprintf(want_latin, sizeof want_latin, "\"latin\":\"%s\"", latin);
    int ok = json && n > 0 && (size_t)n < sizeof want_t && m > 0 && (size_t)m < sizeof want_latin &&
             strstr(json, want_t) && strstr(json, want_latin) && strstr(json, "\"space\":true");
    printf("%s %s -> %s\n", ok ? "ok  " : "FAIL", latin, json ? json : "(null)");
    kanmli_clear_context(kn);
    return ok;
}

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "usage: %s MODEL DEFAULT_WORDS\n", argv[0]);
        return 2;
    }
    // No user folder: nothing is read or learned, so the result is the same on each machine.
    Kanmli *kn = kanmli_open(argv[1], NULL);
    if (!kn) {
        fprintf(stderr, "FAIL: cannot open the model %s\n", argv[1]);
        return 1;
    }
    int rows = kanmli_set_default_words(kn, argv[2]);
    if (rows <= 0) {
        fprintf(stderr, "FAIL: cannot read the word list %s\n", argv[2]);
        kanmli_close(kn);
        return 1;
    }
    kanmli_set_dialect(kn, KANMLI_STANDARD);
    int ok = kanmli_dialect(kn) == KANMLI_STANDARD;
    kanmli_set_dialect(kn, KANMLI_DARIJA);
    ok &= kanmli_dialect(kn) == KANMLI_DARIJA;
    ok &= check(kn, "slm", "سلام");
    ok &= check(kn, "labas", "لاباس");
    ok &= check(kn, "bghit", "بغيت");
    ok &= check(kn, "3afak", "عافاك");
    kanmli_close(kn);
    return ok ? 0 : 1;
}
