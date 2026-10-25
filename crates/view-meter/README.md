# view-meter

The meter pass: a view's wasm rewritten so it carries its own bounds.

On the desktop and Android, wasmtime counts a view's fuel and bounds its
memory at run time: the `memory.view_bytes` budget
(`ViewLimits`: linear memory plus 8 bytes per table element). On iOS the
views run in JavaScriptCore, which has neither, and a page stuck in a wasm
loop cannot be stopped from outside (wasm-mobile S0-webkit §7). So
[`meter`] compiles both bounds into the module, with the same numbers and
the same answers:

- **What a runner takes.** [`accepts`] is the one rule every view runner
  applies before it compiles a view: the module validates against
  [`FEATURES`], and none of the shapes below is in it. Anything else is
  refused as [`Refusal::Unsupported`], so untrusted network bytes never
  reach the rewrite unchecked, and wasmtime and JavaScriptCore take and
  refuse the same views. The shapes: an imported memory or table; an
  `externref` table or global (its barriers are control flow the pass
  does not replay); a start function (it would run before the fuel is
  set); an export named [`GAS`]; a function type at the 1000-parameter
  or 1000-result limit (the count would take it past); and a module
  whose metered form could pass one of wasm's other limits (locals per
  function, a body's size, the numbers of functions, types, globals,
  exports and element segments), bounded from what the pass adds without
  running it (`accepts.rs`). So whatever [`accepts`] takes, [`meter`]
  meters: it applies the same rule first, and validates its output again
  before it returns it.
- **Fuel.** The count wasmtime 48 keeps (`wasmtime-environ`
  `default_operator_cost`, `wasmtime-cranelift` `fuel_before_op` /
  `pre_translate_bulk_op`): 1 per operator except `nop`, `drop`, `block`,
  `loop`, `unreachable`, `return`, `else`, `end`; 1 more per function
  invocation; the length on `memory.copy`, `memory.fill`, `memory.init`,
  `table.copy`, `table.fill`, `table.init` and the delta on `table.grow`.
  It is charged where wasmtime charges it and checked exactly where
  wasmtime checks it: at function entry, at every loop header, and after
  a size-charged operator or before a `memory.grow` (charged nothing per
  page) unless wasmtime sees its length as a constant
  of at most 128 (`constants.rs` replays wasmtime's translator to know
  when it does). Like wasmtime's `fuel_var`, the count is the fuel
  consumed, below 0 while fuel is left, and a check traps once it is 0
  or more. It never leaves a register between an export's entry and exit:
  every function of the module takes it as one more parameter and gives
  it back as one more result (imports keep their type, and an import used
  as a value is reached through an adapter of the widened type).
- **The host's side** is one exported mutable `i64` global, [`GAS`]: the
  fuel left. The host sets it to its budget before a call and reads it
  after; each exported function is a wrapper of its original type that
  passes the negated [`GAS`] in and stores the negated count back. For a
  call that returns, used = budget - left, wasmtime's fuel count for the
  call. A call can run past its budget between two checks and return, as
  it does under wasmtime: [`GAS`] is then below 0, which is not an
  out-of-fuel stop (wasmtime's `get_fuel` reports 0 there, so the host
  caps the use it reports at the budget).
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
- **After a trap**, [`stop`] reads [`GAS`]: out of fuel, past the memory
  budget, or the view's own trap. The module gives no use for a trapped
  call: the view's own trap leaves [`GAS`] at what the host armed (the
  count is in a register, never written back there), and wasmtime's own
  count after a trap is the last one it stored.
- **Imports must not call back into the module.** An import call passes
  no count and stores none in [`GAS`] first: an import that called an
  export would start it from a stale [`GAS`], and the outer wrapper's
  store would drop what the inner call used. The view ABI's one import,
  `panicked`, does not call back.

The derived module carries one export more than the five the view ABI
names ([`GAS`]); the author ABI is unchanged and no view imports or
exports anything new. The output is deterministic: the same input and
budget give the same bytes.

Map: `src/lib.rs` is the rewrite; `accepts.rs` is the rule a module must
pass; `constants.rs` finds where wasmtime folds a length; `main.rs` is
the command
(`view-meter <in.wasm> <out.wasm> <view_bytes>`); `tests/` is the runner
equivalence gate against wasmtime (SPEC §13.3 (a)).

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

## Where wasmtime folds a length (`src/constants.rs`)


wasmtime 48 charges `memory.copy`, `memory.fill`, `memory.init`,
`table.copy`, `table.fill`, `table.init` and `table.grow` by their length
(delta) and checks the budget after the charge, except when that length
is a compile-time constant: then the cost joins the straight-line run and
the check happens only past 128 (`wasmtime-cranelift` `func_environ.rs`,
`pre_translate_bulk_op` and `value_as_const_int`). "Constant" means the
Cranelift SSA value is an `iconst`, and a `local.get` reads its variable
through Cranelift's SSA builder (`cranelift-frontend` `ssa.rs`, Braun et
al.). That builder sees through `local.set` and `local.tee`, through
the variables wasmtime keeps for each block's parameters and results,
through
blocks with one predecessor and through joins where every predecessor
carries the same definition, and it leaves a phi it cannot yet prove
redundant: whether a length read after a loop is a constant depends on
whether the same variable was read inside the loop before the loop was
closed, and on every join wasmtime's own code adds inside the loop. A
pass that only looked at the instruction before the operator checks
where wasmtime does not; one that reasoned per wasm block would too.

So this module replays the translation: as the validator walks each
original body, it builds the blocks wasmtime builds (`code_translator.rs`
for the wasm control flow; `func_environ.rs` for its own: the two-way
join of every fuel check, the lazy initialization of a funcref read, the
loops of `table.fill`, `table.grow`, `table.init` and `table.copy`), with
the same predecessor order and sealing order, the same reachability (no
dead code; nothing after a load or store past the memory's maximum),
and runs Cranelift's own variable lookup on them at each `local.get`,
with values reduced to "this `iconst`" or "something else". The operand
stack keeps each value's identity, as the translator's does.

An `externref` table or global, whose garbage collector barriers would
add control flow of their own, is refused before (`accepts`), so every
table here holds `funcref`s.

The blocks replayed are those of wasmtime-internal-cranelift 48.0.7 and
cranelift-frontend 0.135.7 (a test pins both versions: re-audit this
module before moving either), under the `Config` the view runners use:
- `consume_fuel` on: the fuel checks and their joins exist;
- `epoch_interruption` off: its check would add a join at every loop
  header and function entry;
- `table_lazy_init` on: `call_indirect` and a funcref `table.get` join
  after the lazy initialization, `table.fill` and `table.copy` loop
  per element (off, they are a plain read, a memset and a memcpy).

The SSA builder keeps each variable's definitions in a dense array by
block, as Cranelift's `SSABuilder` does, so the replay's memory follows
Cranelift's on the same body.

The result maps each size-charged operator wasmtime sees a constant
length for (by its byte offset in the module, where the rewrite reads it
again) to the cost wasmtime folds for it.
