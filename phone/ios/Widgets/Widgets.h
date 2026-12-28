// The C functions of `crates/wake-extension` the Widgets extension calls.
#include <stdint.h>

// What stands for this device's accounts at a glance, as `Glance`'s JSON: the panels each network it enrolled with
// makes, and what all of them have for one use as one, `rows` rows of each. The network `chain` is asked now, every one
// where it is "", and none where it is null; the others' stand as they were last read. The pictures they show are files in
// `folder`, by the names the JSON gives. In the language the app speaks, and until it spoke, in the first of the reader's
// `languages` (tags, comma apart) it knows. Null where it could not be said. Freed with `ducktape_wake_free`.
char *ducktape_wake_glance(const char *folder, const char *chain, uint8_t rows, const char *languages);

// How far along the thing `named` (a row's `follows`) is now, as `Followed`'s JSON, or as it was last read where its
// network does not answer. `folder` and `languages` as above. Null once there is nothing of it. Freed with
// `ducktape_wake_free`.
char *ducktape_wake_followed(const char *folder, const char *named, const char *languages);

// How the card kept as `card` (`CardAttributes`) looks after a move, as `Drawn`'s JSON: `at` as the move says it in the
// clear, the rest opened from `words`, or as the card was put up where they do not open. No item and no network is read.
// Null where `card` does not read. Freed with `ducktape_wake_free`.
char *ducktape_wake_card(const char *card, uint32_t at, const char *words);
void ducktape_wake_free(char *text);
