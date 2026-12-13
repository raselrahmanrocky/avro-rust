/* avro.h -- the C surface of the Avro engine.
 *
 * A host includes this header, links avro_ffi.{dll,lib} (or the static
 * library) and owns every buffer it passes in. The library never frees
 * caller memory and never takes ownership of it.
 *
 * Rules the implementation keeps:
 *
 *  - Every entry point is `extern "C"` and catches panics; a panic becomes
 *    `AVRO_STATUS_PANIC` and never unwinds into the host.
 *  - No Rust type crosses the boundary: no String, no Vec, no trait object.
 *  - A handle is opaque; only the functions that take it may use it, and a
 *    freed handle is never valid again.
 *
 * Threading: a handle is not thread-safe. One engine belongs to one thread
 * at a time; each shell owns one engine per input context.
 */
#ifndef AVRO_H
#define AVRO_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The contract version. `avro_abi_version` returns it; a shell refuses a
 * library whose value is not the one it was built against (two versions can
 * coexist in the process, but not on one handle).
 *
 * 1: the version probe only.
 * 2: the engine handle, key events and edits.
 * 3: the candidate list (avro_engine_suggest and its readers).
 */
#define AVRO_ABI_VERSION 3u

/* Return codes. Zero is success; every function returns one. */
typedef enum {
  AVRO_STATUS_OK = 0,
  AVRO_STATUS_NULL = 1,        /* a required pointer was NULL */
  AVRO_STATUS_BAD_UTF8 = 2,    /* text was not valid UTF-8 */
  AVRO_STATUS_BAD_ARGUMENT = 3,/* an enum was out of range, or a version mismatched */
  AVRO_STATUS_LAYOUT = 4,      /* the layout document was invalid or could not be used */
  AVRO_STATUS_MAPPING = 5,     /* the mapping text was not a mapping file */
  AVRO_STATUS_PANIC = 6,       /* the engine panicked; the handle may be stale */
  AVRO_STATUS_EDIT_OVERFLOW = 7/* the replacement does not fit AVRO_INSERT_CAP */
} avro_status;

/* Output encoding. */
typedef enum {
  AVRO_MODE_UNICODE = 0,
  AVRO_MODE_ANSI = 1,
} avro_output_mode;

/* Typing style. */
typedef enum {
  AVRO_STYLE_MODERN = 0,
  AVRO_STYLE_OLD = 1,
} avro_style;

/* Engine on/off (`enumMode`): SysDefault passes every key to the host. */
typedef enum {
  AVRO_KEYBOARD_SYS_DEFAULT = 0,
  AVRO_KEYBOARD_BANGLA = 1,
} avro_keyboard_mode;

/* Which phase of a keystroke an event is. */
typedef enum {
  AVRO_PHASE_DOWN = 0,
  AVRO_PHASE_UP = 1,
  AVRO_PHASE_TEST = 2,
} avro_phase;

/* One normalised key event, by value. */
typedef struct {
  uint32_t vk;        /* platform-neutral virtual key, 0 when only `ch` matters */
  uint32_t ch;        /* the produced character, 0 when the key produces none */
  uint8_t shift;
  uint8_t ctrl;
  uint8_t alt;
  uint8_t win;
  uint8_t caps_lock;
  uint8_t phase;      /* an avro_phase */
  uint8_t reserved[2];/* explicit padding: zero, and ignored */
} avro_key_event;

/* What the shell must do for one key. By value, caller-owned, no pointers,
 * so there is nothing to free.
 *
 * `erase` is measured in UTF-16 code units: replace that many units before
 * the caret with `insert` when `has_insert` is 1. `insert` is the UTF-8 of the
 * replacement, at most AVRO_INSERT_CAP bytes, NUL-terminated; `insert_len` is
 * its length. A replacement longer than the buffer, or one that is not valid
 * UTF-8, is reported as 0 bytes with `has_insert` 0 and the status
 * AVRO_STATUS_EDIT_OVERFLOW. */
#define AVRO_INSERT_CAP 2048u

typedef struct {
  uint32_t erase;     /* UTF-16 code units to erase before the caret */
  uint8_t commit;
  uint8_t composing;
  uint8_t swallow;    /* 0: the host still types this key */
  uint8_t has_insert; /* 0: the insert buffer is empty (and not valid UTF-8) */
  uint32_t insert_len;
  uint32_t reserved;
  char insert[AVRO_INSERT_CAP + 1u];
} avro_edit;

/* The user settings. `size` and `abi_version` let a newer shell detect an
 * older library: fill `size` with sizeof(avro_settings) and `abi_version`
 * with AVRO_ABI_VERSION, and `avro_engine_set_settings` refuses a mismatch. */
typedef struct {
  uint32_t size;
  uint32_t abi_version;
  uint8_t vowel_formatting;
  uint8_t fix_chandra;
  uint8_t old_style_reph;
  uint8_t numpad_bangla;
  uint8_t ignore_caps_lock;
  uint8_t reserved[3];/* explicit padding: zero, and ignored */
} avro_settings;

/* How a candidate list is built (R-D26). Fill `size` with
 * sizeof(avro_suggestion_options) and `abi_version` with AVRO_ABI_VERSION;
 * avro_engine_suggest refuses a mismatch. A NULL options pointer means the
 * defaults: no English entry, emoji on, no phonetic-first, ten candidates.
 * A zeroed struct is those defaults. */
typedef struct {
  uint32_t size;
  uint32_t abi_version;
  uint8_t include_english; /* offer the typed ASCII text, last */
  uint8_t no_emoji; /* 1: leave emoji out; zero asks for the default */
  uint8_t phonetic_first; /* put the transliteration at the top */
  uint8_t reserved; /* explicit padding: zero, and ignored */
  uint32_t limit; /* how many candidates to keep; zero means one */
} avro_suggestion_options;

/* An opaque engine handle. */
typedef struct avro_engine avro_engine;

/* The ABI version this library implements. */
uint32_t avro_abi_version(void);

/* A human-readable name for a status code; static, never NULL. */
const char *avro_status_name(avro_status status);

/* Creates an engine on the layout document in `layout_xml[0..len)` (UTF-8,
 * the bytes of an `.avrolayout` file) in `style`.
 *
 * `app_id` is the layout id the shell wants to see; pass NULL or an empty
 * string to use the document's own.
 *
 * On AVRO_STATUS_OK `*out` owns an engine that `avro_engine_free` must free.
 * On any other code `*out` is NULL. */
avro_status avro_engine_new(const uint8_t *layout_xml, size_t len,
                            avro_style style, const uint8_t *app_id,
                            size_t app_id_len, avro_engine **out);

/* Frees an engine. NULL is a no-op. */
void avro_engine_free(avro_engine *engine);

/* Handles one key. `out` is filled even when the status is not OK. */
avro_status avro_engine_key(avro_engine *engine, avro_key_event event,
                            avro_edit *out);

/* Forgets the word in progress. */
avro_status avro_engine_reset(avro_engine *engine);

/* Switches the output encoding. */
avro_status avro_engine_set_mode(avro_engine *engine, avro_output_mode mode);

/* Switches the typing style; a style change starts a new word. */
avro_status avro_engine_set_style(avro_engine *engine, avro_style style);

/* Replaces the settings: `settings->size` must be sizeof(avro_settings) and
 * `settings->abi_version` must be AVRO_ABI_VERSION. A change starts a new
 * word, because a pre-base kar or a reph may have been shaped by the old
 * ones. */
avro_status avro_engine_set_settings(avro_engine *engine,
                                     const avro_settings *settings);

/* Turns Bengali input on or off; a change starts a new word, so a key held
 * across the toggle never joins two words. */
avro_status avro_engine_set_keyboard_mode(avro_engine *engine,
                                          avro_keyboard_mode mode);

/* The output encoding, style, settings and keyboard mode currently in use.
 * A getter writes through its pointer only on AVRO_STATUS_OK. */
avro_status avro_engine_get_mode(const avro_engine *engine,
                                 avro_output_mode *out);
avro_status avro_engine_get_style(const avro_engine *engine, avro_style *out);
avro_status avro_engine_get_settings(const avro_engine *engine,
                                     avro_settings *out);
avro_status avro_engine_get_keyboard_mode(const avro_engine *engine,
                                          avro_keyboard_mode *out);

/* The layout id, as UTF-8 into `buf[0..cap)`, NUL-terminated. `*written` is
 * the full length; a buffer that is too small returns AVRO_STATUS_OK with
 * `*written` set and the bytes truncated (the caller compares the two). */
avro_status avro_engine_layout_id(const avro_engine *engine, char *buf,
                                  size_t cap, size_t *written);

/* Builds the candidate list for the word being typed (the phonetic route
 * only; a fixed layout has none) and keeps it for the two readers below.
 * `*count` is how many candidates there are and `*selected` the index a
 * window should highlight; both are zero when there is no list. Every key
 * call drops the list, so call this when the window repaints. */
avro_status avro_engine_suggest(avro_engine *engine,
                                const avro_suggestion_options *options,
                                uint32_t *count, uint32_t *selected);

/* Copies the candidate at `index` (0 is the best) into `buf`, NUL-terminated.
 * `*written` is the full length; an index past the end is
 * AVRO_STATUS_BAD_ARGUMENT with `*written` zero. */
avro_status avro_engine_candidate(const avro_engine *engine, uint32_t index,
                                  char *buf, size_t cap, size_t *written);

/* Copies the transliteration the list was built around into `buf`,
 * NUL-terminated; empty when there is no list. */
avro_status avro_engine_phonetic_text(const avro_engine *engine, char *buf,
                                      size_t cap, size_t *written);

/* Replaces the ANSI mapping with one parsed from the text of a mapping file
 * (`Ansi V1` .. `Ansi V7`). The library does no I/O: the shell reads the
 * file. A change starts a new word. */
avro_status avro_engine_set_ansi_mapping_json(avro_engine *engine,
                                              const uint8_t *json, size_t len);

/* ==========================================================================
 * Learned words (R-D44)
 *
 * The engine remembers which candidate the user committed for a prefix, so the
 * word they chose ranks above one they never chose the next time the same keys
 * are typed. The two pinned rows are never affected: the first stays the word
 * the composition shows and the second the raw keys in phonetic mode.
 *
 * The library does no I/O. A host calls avro_engine_learned_json after a commit
 * and writes the bytes to its own file; at activation it reads the file and
 * hands the bytes to avro_engine_load_learned_json.
 * ========================================================================== */

/* Records `word` for the keys typed so far. Both are UTF-8.
 *
 * A handle with no word in progress records nothing and still answers OK: a
 * fixed layout keeps no key buffer, so its host uses avro_engine_learn_for. */
avro_status avro_engine_learn(avro_engine *engine, const uint8_t *word,
                              size_t word_len);

/* Records `word` for an explicit prefix `keys`, both UTF-8. This is the form a
 * host with several documents uses, where it remembers the prefix itself. */
avro_status avro_engine_learn_for(avro_engine *engine, const uint8_t *keys,
                                  size_t keys_len, const uint8_t *word,
                                  size_t word_len);

/* Copies the learned store as JSON into `buf`, NUL-terminated. `*written` is the
 * full length, so a short buffer is detected the same way as for the other text
 * getters. */
avro_status avro_engine_learned_json(const avro_engine *engine, char *buf,
                                     size_t cap, size_t *written);

/* Replaces the learned store from JSON. A file that is not that shape answers
 * AVRO_STATUS_BAD_ARGUMENT and leaves the previous store in place. */
avro_status avro_engine_load_learned_json(avro_engine *engine,
                                          const uint8_t *json, size_t len);

#ifdef __cplusplus
}
#endif

#endif /* AVRO_H */
