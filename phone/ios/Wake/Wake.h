// The two C functions of `crates/wake-extension` the Wake extension calls.
#include <stddef.h>
#include <stdint.h>

char *ducktape_wake_compose(const char *wake);
void ducktape_wake_free(char *text);
