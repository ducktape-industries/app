// The C functions of `crates/wake-extension` the Wake extension calls.
#include <stddef.h>
#include <stdint.h>

// What a push's `wake` says by its letter alone, no network asked, as `Woken`'s JSON. Said in the language the app
// speaks here, and until it spoke, in the first of the reader's `languages` (tags, comma apart) it knows. Freed with
// `ducktape_wake_free`.
char *ducktape_wake_opened(const char *wake, const char *languages);
// What it says with its notice read from its network, who said it and its pictures, as `Message`'s JSON: `stands` takes
// it with `context` at its words and each time more of it came, on this thread, and the call returns once there is no
// more to come. Each picture is the name of a file in `folder`, read from the network where the folder has it not yet.
void ducktape_wake_message(
    const char *wake, const char *languages, const char *folder, void (*stands)(const char *message, void *context),
    void *context);
// The app's own banner of the notice the push `id` (`Woken`'s) tells, by the id iOS keeps it under, where the person left
// the app before that push came; null else. Freed with `ducktape_wake_free`.
char *ducktape_wake_bannered(const char *id);
void ducktape_wake_free(char *text);
