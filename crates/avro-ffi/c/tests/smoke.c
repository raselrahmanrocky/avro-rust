/* smoke.c -- what a shell does with avro.h, compiled against the real library.
 *
 * Built by build.rs and run by tests/c_smoke.rs. It uses nothing but the
 * header, so a change that breaks the C view of the ABI breaks this first.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "avro.h"

static int failures;

static void expect(int ok, const char *what) {
  if (!ok) {
    fprintf(stderr, "failed: %s\n", what);
    failures++;
  }
}

static unsigned char *read_file(const char *path, size_t *len) {
  FILE *file = fopen(path, "rb");
  long size;
  unsigned char *bytes;
  if (file == NULL) {
    return NULL;
  }
  if (fseek(file, 0, SEEK_END) != 0) {
    fclose(file);
    return NULL;
  }
  size = ftell(file);
  if (size < 0 || fseek(file, 0, SEEK_SET) != 0) {
    fclose(file);
    return NULL;
  }
  bytes = (unsigned char *)malloc((size_t)size + 1u);
  if (bytes == NULL) {
    fclose(file);
    return NULL;
  }
  if (fread(bytes, 1, (size_t)size, file) != (size_t)size) {
    free(bytes);
    fclose(file);
    return NULL;
  }
  fclose(file);
  bytes[size] = 0;
  *len = (size_t)size;
  return bytes;
}

/* The entry point the Rust test calls; named so it never collides with the
 * rustc `main` of the test binary. */
int avro_smoke_main(int argc, char **argv) {
  unsigned char *xml;
  size_t xml_len;
  avro_engine *engine = NULL;
  avro_edit edit;
  char id[64];
  size_t written = 0;

  if (argc != 2) {
    fprintf(stderr, "usage: %s <layout.avrolayout>\n", argv[0]);
    return 2;
  }

  expect(avro_abi_version() == AVRO_ABI_VERSION, "the version probe");
  expect(strcmp(avro_status_name(AVRO_STATUS_OK), "ok") == 0, "a status name");
  expect(avro_status_name((avro_status)99) != NULL, "an unknown status");

  xml = read_file(argv[1], &xml_len);
  if (xml == NULL) {
    fprintf(stderr, "cannot read %s\n", argv[1]);
    return 2;
  }

  /* A NULL out pointer is a bug, not a crash. */
  expect(avro_engine_new(xml, xml_len, AVRO_STYLE_MODERN, NULL, 0, NULL) ==
             AVRO_STATUS_NULL,
         "a NULL out pointer");

  /* The layout document is invalid: refused, and *out is NULL. */
  {
    avro_engine *bad = (avro_engine *)&failures;
    expect(avro_engine_new((const uint8_t *)"<nope/>", 7, AVRO_STYLE_MODERN, NULL,
                           0, &bad) == AVRO_STATUS_LAYOUT,
           "an invalid document");
    expect(bad == NULL, "no engine from an invalid document");
  }

  expect(avro_engine_new(xml, xml_len, AVRO_STYLE_MODERN, NULL, 0, &engine) ==
             AVRO_STATUS_OK,
         "a real layout");
  expect(engine != NULL, "an engine handle");
 /* The phonetic route: the id the shell passes decides the engine, and only
 * a phonetic engine has a candidate list. */
{
  avro_engine *phonetic = NULL;
  avro_key_event key;
  avro_suggestion_options options;
  char text[128];
  size_t len = 0;
  uint32_t count = 0;
  uint32_t selected = 0;
  static const char phonetic_id[] = "avrophonetic*";

  expect(avro_engine_new(xml, xml_len, AVRO_STYLE_MODERN,
                         (const uint8_t *)phonetic_id, sizeof phonetic_id - 1u,
                         &phonetic) == AVRO_STATUS_OK,
         "a phonetic engine");
  expect(avro_engine_set_keyboard_mode(phonetic, AVRO_KEYBOARD_BANGLA) ==
             AVRO_STATUS_OK,
         "phonetic Bangla input");

  /* "bhal", one key at a time, as a shell types. */
  {
    const char *keys = "bhal";
    size_t i;
    for (i = 0; keys[i] != 0; i++) {
      memset(&key, 0, sizeof key);
      key.ch = (uint32_t)keys[i];
      key.phase = AVRO_PHASE_DOWN;
      expect(avro_engine_key(phonetic, key, &edit) == AVRO_STATUS_OK,
             "a phonetic key");
    }
  }

  memset(&options, 0, sizeof options);
  options.size = sizeof(avro_suggestion_options);
  options.abi_version = AVRO_ABI_VERSION;
  options.limit = 10;
  expect(avro_engine_suggest(phonetic, &options, &count, &selected) ==
             AVRO_STATUS_OK,
         "a candidate list");
  expect(count >= 1u, "a candidate for bhal");
  expect(selected < count, "the selected candidate is in range");
  expect(avro_engine_candidate(phonetic, 0, text, sizeof text, &len) ==
             AVRO_STATUS_OK,
         "the first candidate");
  expect(len >= 3u && strlen(text) == len && (unsigned char)text[0] >= 0x80u,
         "a Bengali candidate, NUL-terminated");
  expect(avro_engine_phonetic_text(phonetic, text, sizeof text, &len) ==
             AVRO_STATUS_OK && len >= 3u,
         "the transliteration");
  expect(avro_engine_candidate(phonetic, count, text, sizeof text, &len) ==
             AVRO_STATUS_BAD_ARGUMENT && len == 0,
         "an index past the end");

  options.abi_version = AVRO_ABI_VERSION + 1u;
  expect(avro_engine_suggest(phonetic, &options, &count, &selected) ==
             AVRO_STATUS_BAD_ARGUMENT,
         "options from another version");

  /* A reset drops the buffer, and with it the list. */
  expect(avro_engine_reset(phonetic) == AVRO_STATUS_OK, "a phonetic reset");
  options.abi_version = AVRO_ABI_VERSION;
  expect(avro_engine_suggest(phonetic, &options, &count, &selected) ==
             AVRO_STATUS_OK && count == 0u,
         "nothing to suggest after a reset");

  /* An emoticon is a candidate too, next to the typed text. */
  {
    const char *face = ":)";
    size_t i;
    for (i = 0; face[i] != 0; i++) {
      memset(&key, 0, sizeof key);
      key.ch = (uint32_t)face[i];
      key.phase = AVRO_PHASE_DOWN;
      expect(avro_engine_key(phonetic, key, &edit) == AVRO_STATUS_OK,
             "an emoticon key");
    }
  }
  expect(avro_engine_suggest(phonetic, &options, &count, &selected) ==
             AVRO_STATUS_OK && count >= 2u,
         "an emoticon and the emoji it stands for");

  avro_engine_free(phonetic);
}

/* A fixed layout has no list, so asking is a successful empty answer. */
{
  uint32_t count = 99u;
  uint32_t selected = 99u;
  expect(avro_engine_suggest(engine, NULL, &count, &selected) == AVRO_STATUS_OK &&
             count == 0u && selected == 0u,
         "a fixed layout suggests nothing");
}

 free(xml);

  /* The defaults a shell sees before it sets anything. */
  {
    avro_output_mode mode;
    avro_style style;
    avro_keyboard_mode keyboard;
    avro_settings settings;
    expect(avro_engine_get_mode(engine, &mode) == AVRO_STATUS_OK && mode == AVRO_MODE_UNICODE,
           "the default mode");
    expect(avro_engine_get_style(engine, &style) == AVRO_STATUS_OK && style == AVRO_STYLE_MODERN,
           "the default style");
    expect(avro_engine_get_keyboard_mode(engine, &keyboard) ==
               AVRO_STATUS_OK && keyboard == AVRO_KEYBOARD_SYS_DEFAULT,
           "the default keyboard mode");
    expect(avro_engine_get_settings(engine, &settings) == AVRO_STATUS_OK,
           "the default settings");
    expect(settings.size == sizeof(avro_settings), "the settings size");
    expect(settings.abi_version == AVRO_ABI_VERSION, "the settings version");
  }

  /* While the engine is off every key belongs to the host. */
  {
    avro_key_event key;
    memset(&key, 0, sizeof key);
    key.vk = 0x4A;
    key.phase = AVRO_PHASE_DOWN;
    expect(avro_engine_key(engine, key, &edit) == AVRO_STATUS_OK, "a key while off");
    expect(edit.erase == 0 && edit.insert_len == 0 && edit.swallow == 0,
           "an untouched key while off");
  }

  expect(avro_engine_set_keyboard_mode(engine, AVRO_KEYBOARD_BANGLA) == AVRO_STATUS_OK,
         "Bengali input on");

  /* j on National (Jatiya) types ক. */
  {
    avro_key_event key;
    memset(&key, 0, sizeof key);
    key.vk = 0x4A;
    key.phase = AVRO_PHASE_DOWN;
    expect(avro_engine_key(engine, key, &edit) == AVRO_STATUS_OK, "a Bengali key");
    expect(edit.erase == 0 && edit.swallow == 1 && edit.has_insert == 1,
           "the edit replaces the key");
    expect(edit.insert_len == 3, "U+0995 is three bytes of UTF-8");
    expect(edit.insert[0] == (char)0xE0 && edit.insert[1] == (char)0xA6 &&
               edit.insert[2] == (char)0x95 && edit.insert[3] == 0,
           "the UTF-8 bytes of U+0995, then the terminator");
  }

  /* A release and a query are not edits. */
  {
    avro_key_event key;
    memset(&key, 0, sizeof key);
    key.vk = 0x4A;
    key.phase = AVRO_PHASE_TEST;
    expect(avro_engine_key(engine, key, &edit) == AVRO_STATUS_OK, "a test query");
    expect(edit.erase == 0 && edit.insert_len == 0, "a test query edits nothing");
  }

  /* The layout id, both ways round. */
  expect(avro_engine_layout_id(engine, id, sizeof id, &written) == AVRO_STATUS_OK,
         "the layout id");
  expect(written == strlen(id), "the layout id length");
  expect(avro_engine_layout_id(engine, id, 1, &written) == AVRO_STATUS_OK && written > 1,
         "a short buffer reports the full length");

  /* Settings from another version are refused, not read. */
  {
    avro_settings stale;
    expect(avro_engine_get_settings(engine, &stale) == AVRO_STATUS_OK,
           "the settings to mutate");
    stale.abi_version = AVRO_ABI_VERSION + 1u;
    expect(avro_engine_set_settings(engine, &stale) == AVRO_STATUS_BAD_ARGUMENT,
           "a settings struct from another version");
  }

  /* The mapping file is text, and text that is not one is refused. */
  expect(avro_engine_set_ansi_mapping_json(engine, (const uint8_t *)"not json", 8) ==
             AVRO_STATUS_MAPPING,
         "a broken mapping file");

  /* A character that is not a Unicode scalar value is refused. */
  {
    avro_key_event key;
    memset(&key, 0, sizeof key);
    key.vk = 0x4A;
    key.ch = 0xD800u;
    key.phase = AVRO_PHASE_DOWN;
    expect(avro_engine_key(engine, key, &edit) == AVRO_STATUS_BAD_ARGUMENT,
           "a lone surrogate");
  }

  expect(avro_engine_set_mode(engine, AVRO_MODE_ANSI) == AVRO_STATUS_OK, "ANSI mode");
  expect(avro_engine_reset(engine) == AVRO_STATUS_OK, "a reset");
  expect(avro_engine_set_style(engine, AVRO_STYLE_OLD) == AVRO_STATUS_OK, "old style");

  avro_engine_free(engine);
  avro_engine_free(NULL);

  if (failures != 0) {
    fprintf(stderr, "%d C smoke checks failed\n", failures);
    return 1;
  }
  printf("the C view of the ABI behaves\n");
  return 0;
}