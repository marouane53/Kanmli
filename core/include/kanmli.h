// C API of kanmli-core (core/src/lib.rs). All returned strings are UTF-8 JSON owned by the
// handle, valid until the next call on that handle. Call from one thread.
#ifndef KANMLI_H
#define KANMLI_H
#include <stdbool.h>
#include <stdint.h>

typedef struct Kanmli Kanmli;

enum { KANMLI_SPACE = 0, KANMLI_ENTER = 1, KANMLI_PUNCT = 2, KANMLI_RAW_SPACE = 3, KANMLI_RAW = 4, KANMLI_PICK = 5 };
// Dialects. Darija and standard Arabic are tuned and measured; the others use the engine's model.
enum {
    KANMLI_DARIJA = 0, KANMLI_STANDARD = 1, KANMLI_AUTO = 2,
    KANMLI_EGYPTIAN = 3, KANMLI_LEVANTINE = 4, KANMLI_GULF = 5, KANMLI_IRAQI = 6
};

Kanmli *kanmli_open(const char *model_path, const char *user_dir);
void kanmli_close(Kanmli *kn);
const char *kanmli_push(Kanmli *kn, uint32_t ch);
const char *kanmli_pop(Kanmli *kn);
const char *kanmli_list(Kanmli *kn);
const char *kanmli_commit(Kanmli *kn, uint32_t index, uint32_t how);
const char *kanmli_reopen(Kanmli *kn, const char *latin, uint32_t rank);
void kanmli_reset(Kanmli *kn);
void kanmli_clear_context(Kanmli *kn);
void kanmli_set_dialect(Kanmli *kn, uint32_t dialect);
uint32_t kanmli_dialect(Kanmli *kn);
void kanmli_set_learning(Kanmli *kn, bool on);
// Forget active learning. Check kanmli_flush afterwards to confirm journal and snapshot cleanup.
void kanmli_forget(Kanmli *kn);
bool kanmli_flush(Kanmli *kn, uint32_t timeout_ms);
bool kanmli_export(Kanmli *kn, const char *path);
int32_t kanmli_import(Kanmli *kn, const char *path);
bool kanmli_correct(Kanmli *kn, const char *key, const char *wrong, const char *fin);
bool kanmli_cancel_weak(Kanmli *kn, const char *key, const char *word);
void kanmli_settle(Kanmli *kn);
const char *kanmli_letters(Kanmli *kn, const char *latin, uint32_t pos);
const char *kanmli_recent(Kanmli *kn, uint32_t n);
void kanmli_forget_item(Kanmli *kn, const char *latin, const char *word);
uint32_t kanmli_arabic_punct(uint32_t ch);

// Writing profiles, the base layer and the score (Kanmli 0.3). Profile results are JSON
// {"ok","error","name","entries","chosen","own","often","rejected","latin","skipped"}.
void kanmli_set_utc_offset(Kanmli *kn, int32_t seconds_east);
void kanmli_set_bundled_base(Kanmli *kn, const char *path);
const char *kanmli_base_info(Kanmli *kn);
const char *kanmli_check_profile(Kanmli *kn, const char *path);
// The optional listing is created exclusively. An existing listing fails the save before the profile changes.
const char *kanmli_save_profile(Kanmli *kn, const char *path, const char *listing_path, const char *name);
const char *kanmli_use_as_base(Kanmli *kn);
const char *kanmli_load_profile(Kanmli *kn, const char *path, bool as_base);
bool kanmli_remove_base(Kanmli *kn);
const char *kanmli_score(Kanmli *kn, uint32_t days);

// The default word list (data/default-words.tsv, inside the app): rows used, -1 if unreadable.
// Info: {"words","names"}.
int32_t kanmli_set_default_words(Kanmli *kn, const char *path);
const char *kanmli_default_words_info(Kanmli *kn);

#endif
