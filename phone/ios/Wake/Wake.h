// The C functions of `crates/wake-extension` the Wake extension calls.
#include <stddef.h>
#include <stdint.h>

// What a push's `wake` says, as `Woken`'s JSON: `opened` by its letter alone, `woken` with its notice's words read from
// its network, which it waits for. Said in the language the app speaks here, and until it spoke, in the first of the
// reader's `languages` (tags, comma apart) it knows. Freed with `ducktape_wake_free`.
char *ducktape_wake_opened(const char *wake, const char *languages);
char *ducktape_wake_woken(const char *wake, const char *languages);
void ducktape_wake_free(char *text);
