// Link check for the Rust core on Linux: type Latin letters, read the Arabic result.
// Usage: core_smoke MODEL DEFAULT_WORDS
#include <stdio.h>
#include <string.h>

#include "kanmli.h"

// Type `latin`, then commit the top candidate with Space. Returns 1 if the result is `want`.
static int check(Kanmli *kn, const char *latin, const char *want) {
    for (const char *p = latin; *p; p++) kanmli_push(kn, (unsigned char)*p);
    const char *json = kanmli_commit(kn, 0, KANMLI_SPACE);
    char expected[128];
    snprintf(expected, sizeof expected, "{\"t\":\"%s\",", want);
    int ok = strncmp(json, expected, strlen(expected)) == 0;
    printf("%s %s -> %s\n", ok ? "ok  " : "FAIL", latin, ok ? want : json);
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
    int ok = 1;
    ok &= check(kn, "slm", "سلام");
    ok &= check(kn, "labas", "لاباس");
    ok &= check(kn, "bghit", "بغيت");
    ok &= check(kn, "3afak", "عافاك");
    kanmli_close(kn);
    return ok ? 0 : 1;
}
