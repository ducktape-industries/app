// The C functions of `crates/wake-extension` the Wake extension calls.
#include <stddef.h>
#include <stdint.h>

// What a push's `wake` says, as `Woken`'s JSON: `opened` by its letter alone, `woken` with its notice's words read from
// its network, which it waits for. Said in the language the app speaks here, and until it spoke, in the first of the
// reader's `languages` (tags, comma apart) it knows. Freed with `ducktape_wake_free`.
char *ducktape_wake_opened(const char *wake, const char *languages);
char *ducktape_wake_woken(const char *wake, const char *languages);
// Who the `account` that `Woken` names (its `by`) is on the network `chain`, as `Who`'s JSON, which it waits for; null
// where the network does not say. Freed with `ducktape_wake_free`.
char *ducktape_wake_who(const char *chain, const char *account);
// The name of a file in `folder` that holds a picture one of them names, `spelled` as it does (`picture`, `face`),
// read from the network `chain` where the folder has it not yet, which it waits for; null where the network does not
// give it. Freed with `ducktape_wake_free`.
char *ducktape_wake_picture(const char *chain, const char *spelled, const char *folder);
void ducktape_wake_free(char *text);
