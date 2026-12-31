# What Debug mode shows

Debug mode keeps its information in the UI that owns it rather than
painting over views. Turning it on also switches the counters on
([README.md](README.md#turning-it-on)); turning it off hides the
information and stops recording, and leaves the views' rendering and input
as they are.

## The phone's Settings

While Debug mode is on, Settings lists under Memory each view's WASM memory and its CPU and tick costs,
then the trees it received and how many changed, the host's native renders
and the inputs it saw. Agent chat messages show their recorded token usage
on their own, through the HostDebug subscription.

- A tree counts as changed when its root or one of its existing style
  definitions differs. A style reparsed equal, or a style table only
  extended, is not a change (`tree.arrivals`, `tree.changes`).
- Inputs are the host's own press, key and typing activations
  (`activations`), not background transitions or inferred causes.
- A render is not a GPU presentation, and not evidence of unnecessary
  work.
- The counters are the registry's: they count only while recording is on
  and survive switching it off and on. No per-node map, history of
  authored paths, border or HUD is kept.

Settings reads memory and performance on the draws it makes anyway, with no
timer and no redraw of its own. A rate needs two observations, so a single
one shows n/a, and so does a view's measurement the shell does not know.
Measuring costs something itself: compare performance with Debug mode off.

## The Memory pane

On the desktop, turn on **Settings › About › Debug mode** and open
**Memory**, the row below it. The pane reads memory ownership on each draw;
**Read regions again** reads both ownership and the OS's regions again.
`ducktape-app ax inspect memory --regions` gives the same reading through
the AX door, which Debug mode opens.

On a phone, Debug mode adds the memory and cost readings to Settings, under Memory. The app
process's footprint is not the sum of the views' WASM memory: on iOS the
views run in WebKit's own content process. Tracked native buffers show the
prepared WASM byte buffers and the views' source and decoded images
apart. They are logical payload sizes, not measured resident pages, and
they neither add up to the app's footprint nor cover every GPU allocation.
Decoded images leave out the shell's SVG cache.

Prepared WASM buffers are counted once per shared `host-jsc::Code`, follow
its last holder, and are counted again when invalid cached bytes are
metered again. They are apart from the clean mappings of compiled code. A
high process reading alone does not say what is kept too long: compare its
owner rows within the session before choosing a cache or lifetime fix.
