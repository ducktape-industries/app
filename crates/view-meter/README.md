# view-meter

The meter pass: a view's wasm rewritten so it carries its own bounds.

Wasmtime (the desktop) counts a view's fuel, yields out of a
call each time a slice of it is used, and bounds the view's memory at run
time: the `memory.view_bytes` budget (`ViewLimits`: linear memory plus 8
bytes per table element). JavaScriptCore (iOS) and a page's own
`WebAssembly` do none of these. So [`meter`] compiles them into the module:

- **What a runner takes.** [`accepts`] is the one rule every view runner
  applies before it compiles a view: the module validates against
  [`FEATURES`], and none of the shapes below is in it. Anything else is
  refused as [`Refusal::Unsupported`], so untrusted network bytes never
  reach the rewrite unchecked, and wasmtime and JavaScriptCore take and
  refuse the same views. The shapes: an imported memory or table; an
  `externref` table or global (its barriers are control flow the pass
  keeps no count through); a start function (it would run before the fuel is
  set); an export named [`GAS`]; a function type at the 1000-parameter
  or 1000-result limit (the count would take it past); and a module
  whose metered form could pass one of wasm's other limits (locals per
  function, a body's size, the numbers of functions, types, globals,
  exports and element segments), bounded from what the pass adds without
  running it (`accepts.rs`). So whatever [`accepts`] takes, [`meter`]
  meters: it applies the same rule first. The engine that compiles the
  output validates it, so the pass doesn't: the tests run what it makes of
  every shape on wasmtime, which refuses a module that isn't valid.
- **Fuel** is this pass's own count: 1 per operator except `nop`, `drop`,
  `block`, `loop`, `unreachable`, `return`, `else` and `end`; 1 more per
  function invocation; the length on `memory.copy`, `memory.fill`,
  `memory.init`, `table.copy`, `table.fill` and `table.init`, and the delta
  on `table.grow`. It is checked at function entry, at every loop header and
  after a size-charged operator, so no code runs on for long between two
  checks. For a call that returns it is what
  wasmtime 48 counts for the same call, which the tests compare; nothing
  rests on that, and a wasmtime that counts otherwise needs no change here.
  The count never leaves a register between an export's entry and exit:
  every function of the module takes it as one more parameter and gives it
  back as one more result (imports keep their type, and an import used as a
  value is reached through an adapter of the widened type).
- **A used-up slice pauses, and ends nothing.** A check that finds the slice
  used up calls the one import the pass adds, [`PAUSE`], and goes on with
  the fuel it answers. The host decides there: it answers another slice, or
  it ends the call. A page ends it by terminating the worker the call runs
  in, and the import is what makes that work: WebKit's `terminate` never
  ends a loop that stays inside wasm, and ends one that calls out
  (`crates/host-web/src/seat.js`). An import that throws ends the call by a
  trap, which is how a describe module is held to `program.describe`'s fuel.
- **The host's side** is [`PAUSE`] and one exported mutable `i64` global,
  [`GAS`]: the fuel left of the slice. The host sets it to a slice before a
  call and reads it after; each exported function is a wrapper of its
  original type that passes [`GAS`] in and stores the count back. For a call
  that returns, used = slices given - left. A call can use its slice up
  between two checks and return: [`GAS`] is then below 0, and the sum still
  holds.
- **Memory.** Every `memory.grow` and `table.grow` first asks one helper
  the pass adds: the memory and every table as they are plus what the
  grow adds, against `view_bytes`. Past it the call traps with [`GAS`]
  set to [`GROW_REFUSED`] (a value no fuel trap leaves, so the one export
  carries both answers). Within it, a grow wasmtime answers with `-1`
  (past the module's own maximum) still answers `-1` and holds nothing,
  so it counts nothing: the budget is asked before the grow, in
  wasmtime's order, rather than every `-1` turned into a trap. (The
  desktop's `ViewLimits` records such a grow today, so a run of them can
  refuse a later grow there that fits here: the host's to fix.) The
  memory and table maxima are lowered to the budget too, and a module
  whose initial memory and tables alone exceed it is refused
  ([`Refusal::Memory`]).
- **After a trap**, [`stop`] reads [`GAS`]: past the memory budget, or a
  trap of another kind. The module gives no use for a trapped call: the trap
  leaves [`GAS`] at what the host armed (the count is in a register, never
  written back there), and wasmtime's own count after a trap is the last one
  it stored.
- **Imports must not call back into the module.** An import call passes
  no count and stores none in [`GAS`] first: an import that called an
  export would start it from a stale [`GAS`], and the outer wrapper's
  store would drop what the inner call used. The view ABI's one import,
  `panicked`, does not call back.

The derived module carries one export ([`GAS`]) and one import ([`PAUSE`])
more than the view ABI names; the author ABI is unchanged and no view
imports or exports anything new. The output is deterministic: the same input
and budget give the same bytes. [`VERSION`] is part of the name a runner
keeps metered code under, and moves with every change to what the pass
makes, so an older pass's code is never served.

Map: `src/lib.rs` is the rewrite; `accepts.rs` is the rule a module must
pass; `tests/` is the runner equivalence gate against wasmtime
(SPEC §13.3 (a)).

The rewrite streams: it never holds the module as a tree. A first read
keeps the few small sections the pass adds to and meters each body,
operator by operator, into a code section it holds whole (`Pass::read`).
A second read writes every section as it is (wasm-encoder's `reencode`)
with the pass's additions appended, and copies that code section in at
its place. So it holds the input, the metered code section and the
output it is copied into: a few times the input (a 2.7 MB view took
213 MB as walrus's tree, 11 MB here). Every function, type and global
the module had keeps its index, and what the pass adds comes after them;
only a body's own locals move, one up, past the count.
