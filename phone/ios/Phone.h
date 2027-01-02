#include <stddef.h>
#include <stdint.h>

// The Rust library's entries the launcher calls (`crates/phone/src/os/ios/ffi.rs`): runs the phone over the app
// container's Documents and Caches paths, and never returns.
void ducktape_phone_main(const char *documents, const char *caches);

// Whether the swipe from anywhere on the screen begins (`App.swift` `Swipe`): back, or at a tab root the tabs'. Its
// finger came down at (x, y) in the window's points, moves at (vx, vy) points per second, rested `held` seconds
// first; 1 when it begins. Main thread, inside UIKit's touch handling: it reads only what the last draw published.
uint8_t ducktape_phone_swipe_begins(double x, double y, double vx, double vy, double held);

// A swipe under way, `x` points to the right of where it started (negative to the left), moving `speed` points per
// second to the right; then let go (Rust judges Back, or the tab it lands on), or ended without going on. Main thread.
void ducktape_phone_swipe_drag(double x, double speed);
void ducktape_phone_swipe_let_go(void);
void ducktape_phone_swipe_cancel(void);

// Whether something under two fingers, their middle at (x, y) in the window's points, hears a pinch (`App.swift`
// `Pinch`); 1 when it does. Main thread, inside UIKit's touch handling. Then that pinch: `delta` how much further apart
// they are than at the last word (0.1 a tenth), `phase` 0 started, 1 moved, 2 let go, 3 taken back.
uint8_t ducktape_phone_pinch_begins(double x, double y);
void ducktape_phone_pinch(double x, double y, double delta, uint8_t phase);

// What a VoIP push's `wake` says, as `Woken`'s JSON, no network asked: in the language the app speaks here, and until it
// spoke, in the first of the reader's `languages` (tags, comma apart) it knows. Freed with `ducktape_phone_text_free`. Main thread.
char *ducktape_phone_wake(const char *wake, const char *languages);
void ducktape_phone_text_free(char *text);

// The ring `id` (`App.swift` `Ring`): `follow` hears its network until it is over, and says so on `ducktape_phone_over`;
// `settled` once it rings here no more; `answered` opens what answers it, or says on `ducktape_phone_call_failed` that
// nothing does; `left` opens what leaves it, hung up in CallKit's own screen. Main thread; none waits.
void ducktape_phone_ring_follow(const char *id);
void ducktape_phone_ring_settled(const char *id);
void ducktape_phone_ring_answered(const char *id);
void ducktape_phone_ring_left(const char *id);

// Whether the person lets this app's alerts show: 1 yes, 0 nobody asked yet, 2 no. Any thread.
void ducktape_phone_alerts(uint8_t allowed);

// A program's notice the OS showed (`App.swift` `Ring`): its payload as JSON, the Unix seconds it was shown at; `front`
// 1 when it came while the app was in front, `opened` 1 when the person opened it: what it leads to opens, or it is said
// on the screen why nothing does. 1 when the OS shows one that came in
// front (unless this phone banners it itself: the app in front on the push's chain). Main thread.
uint8_t ducktape_phone_notice(const char *payload, double at, uint8_t front, uint8_t opened);

// The words `typed` on the notice `id`, one that takes an answer (`Woken`), sent from a thread of Rust's own with no view
// of its network open; `ducktape_phone_sent` hears what came of it, in the app's language, and until it spoke, in the
// first of the reader's `languages` it knows. Main thread.
void ducktape_phone_send(const char *id, const char *typed, const char *languages);

// What one press on a widget does (`PressIntent`), sent to `program` of the network `chain` with no window open: NULL once
// it was, else the words that say it was not, `title` and `why` as JSON, in the language as above. Freed with
// `ducktape_phone_text_free`. Any thread but the main one, for it waits for the network.
char *ducktape_phone_press(const char *chain, const char *program, const char *op, const char *languages);

// This device's push token of `kind` ("voip": PushKit's, as hex), for the device registry; "" when withdrawn.
void ducktape_phone_push_token(const char *kind, const char *token);

// The card asked for under `ticket` (`Cards.swift`): the id iOS gave it and the token that reaches it, as hex; else
// `error` where iOS refused it, all NULL where the person took it down first. A ticket answered already hears nothing.
// Any thread.
void ducktape_phone_card_up(uint64_t ticket, const char *id, const char *token, const char *error);

// The cards that are up changed; `network` 1 where a card's network has to hear it too: one went down, or iOS gave one
// another token. Any thread.
void ducktape_phone_cards_moved(uint8_t network);

// CallKit's audio session up (1) or down (0), for the voice the host plays and records. Main thread.
void ducktape_phone_call_audio(uint8_t active);

// Whether the lock over the app covers it now (`Lock.swift`): `closed` 1, else 0. Each time that changes. Main thread.
void ducktape_phone_lock(uint8_t closed);

// The picture of the icon `set` (NULL the one the app comes with) as a PNG of `length` bytes, alive for the process; NULL
// where the app ships none of that name. Any thread.
const uint8_t *ducktape_phone_app_icon(const char *set, size_t *length);

// How full the battery is in hundredths, whether it is on a cable and whether the phone saves power (1, else 0): at
// launch and each time one of them changes (`App.swift` `Battery`). Main thread.
void ducktape_phone_battery(uint8_t percent, uint8_t charging, uint8_t saves_power);

// The answer to Rust's pick `ticket` (`App.swift` `Files`): `paths` a JSON array of the paths of the copies made, NULL
// when the person cancelled; `error` what went wrong, else NULL. Main thread.
void ducktape_phone_picked(uint64_t ticket, const char *paths, const char *error);

// The answer to Rust's keep `ticket`: `kept` 1 when the person kept the file, 0 when they cancelled; `error` what went
// wrong, else NULL. Main thread.
void ducktape_phone_kept(uint64_t ticket, uint8_t kept, const char *error);

uint8_t ducktape_phone_keep_shows(uint64_t ticket);

// The artifact sheet (`Artifact.swift`, `Pages.swift`, `crates/phone/src/os/ios/artifact.rs`): the fence's content rules as WebKit's
// JSON and the response policy of a page, or of what stands in one (`framed` not 0), alive for the process; the read
// `request` of `address`, answered on `ducktape_phone_artifact_served`; 1 when the host serves `address`; the address
// the sheet `ticket` is at; a link the person tapped, for the app; the sheet `ticket` closed. Main thread.
const char *ducktape_phone_artifact_rules(void);
const char *ducktape_phone_artifact_policy(uint8_t framed);
void ducktape_phone_artifact_read(uint64_t request, const char *address);
uint8_t ducktape_phone_artifact_serves(const char *address);
void ducktape_phone_artifact_at(uint64_t ticket, const char *address);
void ducktape_phone_artifact_link(const char *address);
void ducktape_phone_artifact_closed(uint64_t ticket);

// What the person is asked as the page of a network at `address` wishes to use the camera, the microphone or both (not 0;
// `PageAsks.swift`): `head`, `body`, `refuse` and `allow` as JSON, in the app's language. Freed with
// `ducktape_phone_text_free`. Main thread.
char *ducktape_phone_page_asks(const char *address, uint8_t camera, uint8_t microphone);

// The web pieces' pages (`InlinePages.swift`, `crates/phone/src/os/ios/pages.rs`): 1 when a page loads
// `address`; where page `page` is (`status`: -1 not answered yet, 0 failed, else the HTTP status); an
// address it leaves the app for. Main thread.
uint8_t ducktape_pages_loads(const char *address);
void ducktape_pages_state(uint64_t page, const char *url, const char *title, uint8_t loading, uint8_t back,
                          uint8_t forward, int32_t status);
void ducktape_pages_leave(uint64_t page, const char *address);
// A socket page `page` opened to an address its owner serves: `kind` 0 opened (`text` its address),
// 1 text from the page, 2 closed by the page or its document.
void ducktape_pages_socket(uint64_t page, uint32_t socket, uint8_t kind, const char *text);
