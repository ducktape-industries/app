# Accessibility: what the audit holds

The app is a blind host: it knows no program by name, and every screen inside its chrome is a wasm view whose tree arrives over view-wire. So its accessibility is two things at once, the native shell and every view any program ships, and both are held to one list of rules a machine can check. The AX door (`crates/host/src/ax.rs`) reads the same AccessKit tree GPUI hands the OS, and `GET /audit` judges that tree by the rules below.

This page is kept: a change to a rule (`crates/host/src/ax/audit.rs`, `RULES`) changes it here, and `the_rules_are_the_ones_docs_ax_lists` fails where the ids or severities differ.

When it runs: `ducktape-app ax audit` asks a running app with Debug mode on, for the window in front (`--view` for one view alone, `--walk` to go round it with Tab, `--launcher` for a screen that is not the desk). The phone shell's tests ask the same of every window they leave open, so the merge line walks its screens (`crates/host/src/ax/held.rs`); a view's tree is held by the programs repository, whose own audit (`view_wire::audit`) reads every frame a view's test draws, and the rules below that a tree cannot show are held by the tests §1.3 names.

## 1. The rules

### 1.1 What the audit sees

The rules are computed from what the door produces, and nothing else:

- **The snapshot.** `crates/host/src/ax/tree.rs` `snapshot` returns `Vec<AxNode>` in pre-order paint order. Each `AxNode` has: `id` (door id, `<window>:<path>`; a synthetic child ends in its role, `Link`, then `Link2`…), `role` (the `Debug` name of the AccessKit role, e.g. `CheckBox`, `TextInput`, `GenericContainer`), `name` (a `Label`'s `value` first, else `node.label()`; truncated at 120 chars unless `AX_WHOLE`, masked for `AX_PRIVATE`), `description` (optional; masked for `AX_PRIVATE`), `value` (optional; `node.value()` first, else `numeric_value` as a string; masked for `PasswordInput` and `AX_PRIVATE`), `state` (subset of `focused`, `disabled`, `selected`/`unselected`, `checked`/`unchecked`/`mixed`, `expanded`/`collapsed`, `busy`), `actions` (subset of `press`, `focus`, `set_value`, `type`, `increment`, `decrement`, `expand`, `collapse`, `context_menu`, `scroll_into_view`: one word per AccessKit action the node supports and `POST /act` performs, `tree::ACTIONS`; always empty on a disabled node, and without `set_value` and `type` on a `read_only` one), `in` (scope: `<window>` or `<window>/<program>`), `bounds` (`[x0,y0,x1,y1]` in logical px, only when asked), and, each only when the node has it: `live` (`polite`/`assertive`), `modal`, `level`, `placeholder`, `keyboard_shortcut`, `active_descendant` (on a composite — `Tree`, `ListBox`, `Menu`, `MenuBar`, `Grid`, `EditableComboBox`, `RadioGroup`, `TabList` — the door id of the focused node inside it), `position_in_set`, `size_of_set`, `invalid` (`true`/`grammar`/`spelling`), `required`, `read_only`, `has_popup` (`menu`/`listbox`/`tree`/`grid`/`dialog`), `orientation` (`horizontal`/`vertical`, on any node that has one; AX-107's probe presses a composite's arrows by it), `parent` (the door id of the nearest ancestor the snapshot keeps). Nodes that are hidden, zero-sized or off-viewport are dropped. So is the node gpui gives each scroller (a `GenericContainer`, which no platform tells of): what it scrolls stands in its place. When a modal is active (`modal_active`), only the modal's subtree is returned; the audit reports that boolean.
- **The key bindings.** `crates/host/src/ax/actions.rs` `shortcuts` (served as `GET /keys`) lists `(keys, action name)` pairs reachable from the focused element. It does not link a binding to a node, so a binding never excuses a node; the one thing it can prove is that a named key exists in a context.
- **Key presses.** `crates/host/src/ax/actions.rs` `press_keys` (`POST /key`) drives Tab walks. Walk rules are computed from a sequence of snapshots.

Definitions used by the predicates:

- **actionable**: `actions` is non-empty.
- **named**: `name.trim()` is non-empty.
- **text-input role**: one of `TextInput`, `MultilineTextInput`, `SearchInput`, `EmailInput`, `NumberInput`, `PasswordInput`, `PhoneNumberInput`, `UrlInput` (the set `crates/host/src/ax/tree.rs` `is_text_input` uses).
- **toggle role**: `CheckBox`, `Switch`, `RadioButton`, `MenuItemCheckBox`, `MenuItemRadio`.
- **control role**: `Button`, `Link`, `Tab`, `CheckBox`, `Switch`, `RadioButton`, `MenuItem`, `MenuItemCheckBox`, `MenuItemRadio`, `ListBoxOption`.
- **named-container role**: `Dialog`, `AlertDialog`, `Menu`, `MenuBar`, `TabList`, `RadioGroup`, `Tree`, `ListBox`, `Grid`, `Table`, `Toolbar`, `Log`, `Feed`, `Document`.
- **screen state**: what the window shows when the audit is asked for: a shell `Screen` with what lies over it, and the views in it.
- **walk** (`crates/host/src/ax/audit.rs` `Observer`): from the state's first snapshot, press `tab` as `POST /key` does, each key in an update of its own (a view hears a key once the update that pressed it ends), and snapshot after each, until the first press that brings focus back to where the first press put it: the walk goes round the Tab cycle once (a first press that puts focus nowhere ends it). Never more than `4 (M + 1)` presses, `M` the most nodes offering `focus` any snapshot has shown (a stop scrolled into view mid-walk lengthens the cycle). The count of nodes offering `focus` is no floor: a composite and its chosen row both offer `focus` and are one stop. A `tab` that leaves focus where it was (the view editor keeps Tab, AX-022's note) is followed by `escape tab`, the way out Help gives, once until focus moves, and never under a modal, where `escape` closes the modal: the stay is a step as any other, AX-022 still warns on it, and it is not the focus coming back round. Where the state opens, and after each press, when the focus sits in a composite AX-107 names, with two rows or more (a `Grid`, two cells; a `disabled` one not counted), that has the keys and that no earlier probe of the state read, press its arrow then the arrow back and read the focus after each, waiting up to 500 ms after each for a view to move its active row (the arrow probe, AX-107); an arrow that moved nothing is followed by the next pair AX-107 names (the pair the other way round, then, for a grid whose focused cell has nothing above or below it, its cells' pairs), so a composite whose arrows do nothing costs the probe 1.5 s, and such a grid 2.5 s. The probe's snapshots are not part of the walk. The probe's arrows act (a radio group picks on the arrow, and Settings saves the pick), so `GET /audit` keeps the prefs and what they drive in memory (the theme, the views asking) before a walk and puts back what its probes changed after it, however it ends: a `notify/view/<program>` group with nothing chosen is left so, and prefs.json as it was, save that a language or colours a probe picked come back as a choice made after its pick, so the count kept beside them (`chosen`) has moved on: the person's other devices may have heard the pick, and the later choice stands. Under `view=`, the walk still goes round the whole window, and a step whose focus is on a node the filter drops, and on none it keeps, is not the view's: AX-020, AX-022 and AX-023 skip it, to AX-025 it is focus, and the step after it moved the focus (AX-022); a step with no focused node anywhere is judged. The audit is also told which controls Help lists with a chord (`shell::chords`, AX-114).

Severity: an **error** is a control or a word that somebody cannot reach or hear, and is fixed before the screen ships; a **warn** is reported and counted. Scope: **shell** (native nodes, `in` has no `/`), **view** (`in` is `<window>/<program>`), **both**.

### 1.2 The table

A rule about nodes applies to every node of every snapshot of the screen state. A retired id is never used again (AX-123).

| id | predicate | severity | scope |
|---|---|---|---|
| AX-001 | An actionable node's `role` is neither `Unknown` nor `GenericContainer`. | error | both |
| AX-002 | A node whose `actions` contain `press` or `focus` is named. | error | both |
| AX-003 | A node with a text-input role is named. `description` does not count. | error | both |
| AX-004 | A node with a text-input role other than `PasswordInput` has a `value` key (any string, `""` and the mask included). | error | both |
| AX-005 | A node with a text-input role whose `description` is present has `name != description` (its name is not its placeholder). | warn | both |
| AX-006 | A named node whose `actions` contain `press` or `focus` has a `name.trim()` that contains at least one Unicode alphanumeric character and is not equal, case-insensitively, to its `role` string. | error | both |
| AX-007 | A node with `role == Image` is named. | error | both |
| AX-008 | A node with a named-container role is named. | error | both |
| AX-009 | A node with a toggle role has exactly one of `checked`, `unchecked`, `mixed` in `state`. | error | both |
| AX-010 | A node with `role == ComboBox` has exactly one of `expanded`, `collapsed` in `state`. | error | both |
| AX-011 | A node with a control role whose `actions` lack `press` has `disabled` in `state`. | error | both |
| AX-012 | A node whose `actions` contain `press` also offers `focus`, or has `focused` in `state` (the keys are on it now), or its `parent` chain reaches a composite (`Tree`, `ListBox`, `Menu`, `MenuBar`, `Grid`, `EditableComboBox`, `RadioGroup`, `TabList`) that offers `focus`: a composite's rows are reached by the arrows once the keys are in it. A `ListBox` passes for one while an `EditableComboBox` of its window is `expanded` and offers `focus`: the arrows in that field walk it. A node no element draws (a synthetic child: a `RichText`'s clickable range) passes when its `parent` chain reaches any node that offers `focus`: the box around the text, whose arrows pick a link (AX-117). A shell node (`in` has no `/`) also passes when an ancestor that offers no `press` and holds no `focused` node reports a `keyboard_shortcut`: the chord that hands that box the keys. | error | both |
| AX-013 | A node with `role` `Status` or `Alert` is named. | error | both |
| AX-014 | A node with `role` `Heading` or `Label` is named. | error | both |
| AX-015 | No `id` ends in `~` followed by digits (two elements resolved to one path; `crates/host/src/ax/tree.rs` `door_ids` appends the suffix). | error | both |
| AX-016 | No two nodes with the same `in` and `press` in `actions` share both `role` and `name`. | warn | both |
| AX-017 | A node whose `actions` contain `press` has `bounds` (snapshot taken with `bounds=1`) with width >= 24 and height >= 24 logical px. | warn | both |
| AX-018 | The snapshot of a shell screen state other than the desk (no modal scope active) contains exactly one shell node (`in` has no `/`) with `role == Heading` and `level == 1`: the screen's own name. One the page is scrolled past counts while the tree holds it (`tree.rs` `screen_names`): a reader still goes to it. A part of it has a heading of level 2. | error | shell |
| AX-020 | After every `tab` press of the walk, exactly one node in the snapshot has `focused` in `state` (focus is on a node, not on the window root, and not on an element with no node). | error | both |
| AX-021 | Every node that offered `focus` in the first snapshot has `focused` in `state`, or an `active_descendant`, or is the nearest ancestor that offers `focus` of a `focused` node that offers no `focus` of its own (the keys are on that node, and only that ancestor could have taken them: a `RichText`'s picked link under the box around the text), in at least one snapshot taken after a `tab` press (where the state opened does not count, unless it sat in a `Dialog` or `Menu` a later snapshot no longer shows: a menu hanging from the bar closes when Tab leaves it, and no Tab comes back to the control it opened on), or is a modal `Dialog` or `AlertDialog` that holds the `focused` node in every snapshot of the walk: it takes the keys itself as it opens where no control may, and Tab goes round what it holds. | error | both |
| AX-022 | Every `tab` press of the walk changes which `id` has `focused`. | warn | both |
| AX-023 | While the audit reports a modal scope active, every snapshot of the walk has a node with `focused` in `state` (focus never leaves the modal subtree the snapshot is scoped to). | error | both |
| AX-024 | While a shell node (`in` has no `/`) with `role == Dialog` is in the snapshot, `GET /keys` lists a binding whose `keys` is exactly `escape`. | error | shell |
| AX-025 | While a node with `role == Dialog` is in the snapshot, some node has `focused` in `state`. | error | both |
| AX-101 | A node with `role` `Tab`, `TreeItem` or `ListBoxOption` has exactly one of `selected`, `unselected` in `state`. | error | both |
| AX-102 | A `Status` node has `live == polite`, an `Alert` node `live == assertive`, and both have a `value` key (macOS speaks the value, AT-SPI and UIA the name). | error | both |
| AX-103 | A `Dialog` the Tab walk never leaves (every snapshot's focus is inside it) has `modal == true`. A menu hanging from the bar lets Tab out, and closes as it does, so it is not held to it. | error | both |
| AX-104 | A `Dialog` in any snapshot holds the `focused` node (a descendant, by `parent`). A menu hanging from the bar closes when the keys leave it (§3), so no snapshot shows one with the focus outside. | error | both |
| AX-105 | `MenuItem`, `MenuItemCheckBox`, `MenuItemRadio` have a `Menu` or `MenuBar` ancestor; `Tab` a `TabList`; `RadioButton` a `RadioGroup`; `ListBoxOption` a `ListBox`; `TreeItem` a `Tree`; `Row`/`Cell` a `Table` or `Grid`. | error | both |
| AX-106 | A `Heading` has `level` in 1..=6. | error | both |
| AX-107 | The focus in a `Tree`, `ListBox`, `Menu`, `EditableComboBox`, `TabList` or `RadioGroup` that has rows (a `Tab` and a `RadioButton` are rows too, a `disabled` row is not), or in a `Grid` that has cells (a `disabled` cell is not one, and a header `Row` of `ColumnHeader`s or `RowHeader`s holds none), is on a row (the composite reports it as `active_descendant`), never on the composite. In the arrow probe of each such composite with two rows or more (a `Grid`, two cells) that has the keys where the state opens or where a Tab lands, the arrow moves the active row and the arrow back puts it where it was: the `focused` id after the arrow is not the one before, and after the arrow back it is the one before again; for a `Grid`'s `down` and `up` the `Row` the focus sits in is compared instead of the id, since a grid whose rows have cells of their own puts a row the arrows reach on its first cell. The arrows are the composite's `orientation`'s: `right` then `left` for a horizontal one and for a `TabList` that says none, `down` then `up` otherwise; a `Grid`'s are `down` then `up`, or `right` then `left` when one `Row` holds all its cells. An arrow that moves nothing (the active row at an end) is followed by the pair the other way round; a `Grid`'s rows are followed by its cells' two pairs when the focused cell has no cell above or below it at its place in its row (the first row of an emoji grid over a shorter last one), where `down` and `up` move nothing. A composite has the keys when nothing between the focus and it offers `focus` but a row (`Tab`, `RadioButton`, `ListBoxOption`, a menu item, `TreeItem`, `Row`, `Cell`, `GridCell`): a separate Tab stop inside it (a `RichText`'s links in a message) is not probed from. The shell's tab lists and radio groups are probed as a view's are. | error | both |
| AX-108 | A text field with `invalid` has a non-empty `description` that says why. | error | both |
| AX-109 | A text field with `invalid` and `value == ""` (refused empty) reports `required`. Every native shell field is required. | warn | both |
| AX-110 | A control whose label says work is in flight ("Creating…", "Renaming…", "Loading") has `busy` in `state`. | error | both |
| AX-111 | A text field's placeholder is exported as `placeholder`, and the field's `name` is not equal to it. | warn | both |
| AX-112 | In a view set that says where its rows are (a node with `position_in_set` or `size_of_set`, or a sibling of one with `size_of_set`), each row has both, with `1 <= position <= size`, or none of them says a size: a list still being read says each row's place alone, since nobody knows its total. The list, tree or menu that holds them says the size alone. | error | view |
| AX-113 | A `Button` whose press opens a `Menu` or `Dialog` reports `has_popup`. | warn | both |
| AX-114 | A control the Help lists with a chord reports that chord as `keyboard_shortcut`. Search's "Fill window" and "Move or size window" rows are listed (⌘⇧↩, ⌘⇧M). | warn | both |
| AX-116 | A node offering `increment` or `decrement` has a `value`; one offering `expand` or `collapse` has `expanded` or `collapsed` in `state`. The door offers exactly the words of `tree::ACTIONS` a node supports, and `POST /act` performs each. | error | both |
| AX-117 | A `Link` offers `press` and its name has a word (an alphanumeric). | error | both |
| AX-118 | A `Splitter` is named and offers `focus`. Its arrows are held outside the door (below). | error | view |
| AX-119 | No node with `press` is a descendant of a `Button`, `Link`, `Tab`, `MenuItem` or toggle-role node. | error | both |
| AX-124 | No view's frame is refused for claiming one element id twice: one violation per such view, its `id` the view's scope (`<window>/<program>`), its message naming the view and the sanitizer's words (the id, and the scope it was claimed twice under) and telling the developer to give each its own id. | error | both |
| AX-125 | Every word a window paints (an alphanumeric in it, some of it in sight) is said by a node that stands where the words do: its name, value, description or placeholder has them, whatever the case. What is still drawn while it goes (`a11y::leaving`) is asked nothing. | error | both |
| AX-129 | A shell node of a phone whose `actions` contain `press` has `bounds` at least 44 px wide and 44 px high. What is drawn may be smaller: the target reaches past it. | error | phone's shell |

Notes:

- AX-011 is the converse of what the door does: `snapshot` strips every action from a disabled node, so `disabled ⇒ no press` always holds; the rule catches `no press ∧ not disabled`.
- AX-012's first exemption is the SDK's: `view_wire::audit` (`Unreachable`) excuses a press-only row under a composite that takes focus and hears a key; the door sees the focus and cannot see the key, so it asks the composite to offer `focus`. Spotlight and the empty window are each an `EditableComboBox` (the field, and nothing around it) beside a `ListBox` whose picked row is `selected` and claims the field's active descendant (`aria_active_descendant_of`). The second is the shell's: the keyboard reaches an empty window without the keys by ⌘1…⌘9 (Ctrl elsewhere) or by cycling to it (Ctrl+Tab), the window's box (`pane/N/view`) reports its ⌘N as `keyboard_shortcut`, and the door takes the box's word for the chord, only for a box without the keys: in the window that has them the chord moves nothing, so its nodes are reached as any other's. A control's own chord (Search's ⌘K) presses the control, so an ancestor that offers `press` excuses nothing. The third is the host's: a `RichText`'s links are synthetic children no element draws, reached by the arrows from the box around the text (AX-117).
- AX-016 warns on each pair of rows where two empty windows list the same programs.
- AX-018 is shell-only because what counts as a view's own screen is the view's to say; the headings a view needs are the SDK's audit to hold.
- AX-022 is a warning because a view's growing text field keeps Tab for indenting on purpose (`crates/host/src/render/inputs.rs`). The way out is Esc, then Tab: Esc lets go of Tab for the next key, any other key takes it back, and Esc still does whatever else it did. Help's keys table says so.
- AX-024 is shell-only because a view dialog's close key is the view's own binding; the shell binds `escape` to `CloseOverlay` in `src/shell/keys.rs` under the overlay context.
- AX-102 asks for a `value` beside the name because macOS speaks a live node's value, and AT-SPI and UIA its name.
- AX-107: a row that reports `active_descendant` is brought into sight too, on the first frame it does (`crates/host/src/render/layout.rs`, `reveals`), so a list opens on its picked row. A row along a horizontal composite lies as high as the composite, so the page goes to it only while the composite has the keys, and a page that holds a strip of cards or a chart below the fold opens at its top.
- AX-117: a `RichText` with clickable ranges is a `Group` named by its words, one Tab stop; every range is a `Link` child named by its words, whose press is the range's click (`crates/host/src/render/text/links.rs`). With the keys in the box the arrows move the picked link (Home and End to the ends, no wrap) and Enter clicks it. The picked link is a drawn node that claims the active descendant, since gpui takes the claim only from an element.
- AX-124: view-wire's sanitizer refuses such a frame whole (`identity::DuplicateIdentity`) and the seat stops with those words on its standin; `Door::stopped` lists each stopped view with its window. A duplicate among the shell's own ids is a gpui debug assertion, so every test build panics on it.
- AX-125: a string that is a child of an element is drawn and says nothing: it has no node of its own, so a screen reader passes it by and no rule over the tree can tell. Inside a named control it is the control's to say (the name, and what goes on under it as the description); any other words are a `Label` (`a11y::words`) or a `Heading`. Words drawn short (`5m`, initials, a key's sign) are read as they stand, so "5m" is heard as five metres: the control says them in full, and `a11y::said_otherwise` marks what is drawn, so this rule asks nothing of it. A window keeps what it painted in tests only (`Window::painted_words`), so the door never asks this rule: the shell's tests do (`crates/host/src/ax/held.rs`).
- The door drops a node outside the viewport, so a control that is scrolled away is unaudited. A screen whose controls scroll is audited once at each scroll position; the nodes out of sight are uncounted, not passing.

### 1.3 Held outside the door

These need more than a tree, so a test of their own holds each:

| id | what holds | where |
|---|---|---|
| AX-118 | `left` and `right` move a focused `Splitter`, 8 px, 32 with Shift | `view_aria_tests::phase_two::a_dividers_arrows_move_its_pane_by_eight_or_thirty_two` |
| AX-120 | After a `Dialog` closes, the node that was `focused` before it took the keys is `focused` again, unless the view moved the focus itself. It takes them as it opens, or, opened in a view while the shell had them (an alert over it), as the shell gives them back | the shell's `OverlayLayer::refocus` (`src/shell/layers/overlays.rs`, `src/shell/screens_tests/overlays.rs`); a view dialog's opener, `commands::dialog_exit` (`render::tests::dialog_focus`) |
| AX-127 | When what had the keys goes from a view (a row removed, a fold shut, a dialog's opener), they go to the Tab stop that stood next after it and still stands, else to the one before it, inside the dialog they were in, unless the view moved them itself. A field takes them so only after a key: under a pointer its caret would come up unasked. | `crates/host/src/render/heirs.rs` (`render::tests::heirs`); a view's tests, `testing/focus.rs` of the view SDK |
| AX-126 | What stands in a button, a tick, a tab, an option, a picture, a meter or a label with words of its own is read with it and is no node, a control in it and a status or an alert, which speaks as it comes, aside. A text that is the whole name of the heading, link, row or cell it stands in, or a part of the status or alert it stands in, is not read again. Nor is one in a row, cell, tree item or article its view named, where the name holds its words. What is `invisible()`, as what only the pointer shows is, is no node and no Tab stop, with all it holds. A list, menu, tree, table, dialog, toolbar, region or group with no name stays without one, never named by all it holds. | `crates/host/src/render/hush.rs` (`render::tests::heard`) |
| AX-128 | A text field is one node: the one that has the keys says the field's name, its text, the caret and what is selected, and is told again as they change. | `a11y::field_node` and `a11y::text_field` (`crates/host/src/a11y.rs`), which every field of a view and of the shells goes through (`render::tests::heard`) |
| AX-131 | In the shells, a control the keys come to is brought into sight by every scroller around it, once: what is scrolled after stays, and a pointer's press moves nothing. | `a11y::focus_shown`, `a11y::text_field` and `a11y::scrolls` (`crates/host/src/a11y.rs`), which every control, field and scroller of the shells goes through (`crates/host/src/a11y/tests.rs`) |
| AX-132 | A control the keys come to is brought into sight by the scrollers of its own layer: one in a menu moves nothing under the menu, and a pointer's press moves nothing at all. What scrolls moves by the arrows, Page Up, Page Down, Home and End from any stop inside that takes none of them, and is a stop itself, with a role and a name, where it holds none. What a sheet has no room for is scrolled to in the sheet. | `crates/host/src/render/reached.rs` (`render::tests::reached`) |
| AX-135 | A level, a place in a set, a row and a column are counted from 1 by whoever draws them, as ARIA counts, and handed to AccessKit from 0, with the size of a set on what holds it as well as on its rows: its adapters for Windows and Linux add the 1 and look for the size there, so a first row handed over as 1 is read as the second and without its size. Rows that say a place and no size are of a list still being read: no size is made up for them or for their list, and a browser is told `aria-setsize` -1. The door counts from 1 again. | `a11y::from_zero` and `a11y::at_level` (`crates/host/src/a11y.rs`), `ViewTree::view_aria` (`render::tests::heard`); a number handed over past them is refused by `clippy.toml` and `crates/phone/clippy.toml`; a browser's adapter, `crates/a11y-web/src/aria.rs` |
| AX-121 | Text pairs in `Ink::of` (`src/shell/ink.rs`) reach 4.5:1; control boundaries, state marks and the focus ring 3:1 | `src/shell/ink.rs`, its tests |
| AX-122 | With the OS's reduced motion on, or the app's Animations switch off, no figure asks for a frame | `src/shell/spin.rs`, its tests; the emptied bell, `src/shell/panes_tests.rs`; that the OS's wish is heard as it changes, `crates/host/src/motion.rs`, its tests |
| AX-130 | With the OS's higher contrast on, the look is drawn at Crisp, unless Soft or Crisp was chosen here; taken back there, it is drawn as before | `crates/host/src/session/prefs.rs`, its tests |

AX-115 is held nowhere: a field with a visible caption that is not its label would be `labelled_by` it, and a field with a hint `described_by` it. An element cannot name another's node while its own frame is being built, so gpui needs a relation setter resolved at the frame's end first.

### 1.4 What VoiceOver on the iPhone needs of a screen

The iPhone's adapter is ours (`vendor/accesskit-ios`, wired in `vendor/gpui-ios/src/ios/accessibility.rs`): it makes UIKit's elements out of the same tree, by the rules in `vendor/accesskit-ios/src/elements.rs`. Three of them ask something of whoever draws a screen, on the phone or in a view:

- **A screen has a title, and the title is a `Heading`.** The phone has no windows to name, so the first heading is what tells VoiceOver that another screen is here: it says the title and starts reading there. A screen without one comes in silence. A page that slides in, a sheet and a dialog are each a screen.
- **What is leaving is hidden.** A page that slides off, a sheet going down and a node playing its exit are drawn for a moment beside what replaced them. Whoever draws them so wraps them in `a11y::leaving` (`crates/host/src/a11y.rs`), or the reader meets two titles, takes neither for a new screen, and can press what is gone. The host does it for every view (`render::tests::leaving`) and the phone's shell for its own screens, tabs, sheets, alert, networks drawer and notices (`shell::tests::leaving`).
- **A thing that is pressed says so by its role.** A node with the role of a place (`Dialog`, `List`, `Toolbar`, `Region`) is one the reader goes into, whatever it listens to: a sheet's panel takes presses only so that its scrim does not. Any other node that listens for a click, a `Button` or a bare one, is one element, with the plain words in it as its name; what is pressable inside it stands as an element of its own after it.

A `description` is said right after the name, and the two-finger scrub is the Escape key, then the phone's own Back.

On every platform a press a reader makes arrives as a pointer's press in the middle of the node, and in a browser on an iPhone as a finger's touch there and nothing else (`crates/a11y-web`, README). So a control that is dragged too, as the handle of a docked sheet is, answers whatever came down on it and went nowhere: one that takes every finger for a drag, or waits to hear that the press was a reader's, is announced and does nothing (`render::tests::sheet`).

### 1.5 What a screen reader in a browser needs of a screen

A browser's adapter is ours too (`crates/a11y-web`, whose README has its rules): it keeps the tree on the page as elements with ARIA's roles. Three of ARIA's own rules ask something of whoever draws a screen:

- **A control is heard by its name alone.** What stands in a button, a tab or a row of a list is told of to nobody, so what a person must know to press it is in its name or its `description`.
- **A person jumps from heading to heading.** A screen's title and each part's title are `Heading`s, with their `level`.
- **A press on what a control holds is a control of its own.** A row that holds a button is two stops for a reader, the row and the button, and each needs a name that says which row it is of.

## 2. Coverage

One answer holds the violations, one per `(rule, id)`, and two numbers over the nodes the audit was asked about:

- **Actionable coverage** (`coverage.actionable`): of the actionable nodes, the part with no error-severity violation. This is the headline: what a keyboard or screen-reader user can operate.
- **Rule coverage** (`coverage.rule`): `1 − Σ_r |fail_r| / Σ_r |applicable_r|` over every rule `r`, error and warn, where `applicable_r` is the set of nodes (or walk steps) the rule's antecedent selects. It moves when a rule is fixed, even on nodes that are not actionable (headings, status nodes).

Both are a floor on what the OS receives, not a proof of delivery: the door reads the tree before the OS's adapter does, and drops what the adapters do not (nodes hidden, of no size or off the viewport, and everything outside the topmost modal). What an adapter speaks is only proved with a screen reader on that OS.

## 3. Decided

Settled on 2026-09-28; a rule or a screen that goes against one is wrong.

- **An empty window without the keys** keeps its program rows and its Program switch. A press on one, from the pointer or from assistive technology, gives that window the keys, then opens the program there (`WindowRoot::open_here`). No Tab stop per unfocused window.
- **Menus hanging from the bar** (Account, Node status, the bell, Networks) close when the keys leave them: Tab or Shift+Tab past their ends, a click elsewhere, anything else. The keys stay where they went. They are not modal and trap nothing, so AX-103 does not hold them to it, and AX-021 counts the control that opened one as reached when the walk closed it.
- **The dialogs over a scrim** (Spotlight, Settings, Approve) are modal: they take the keys as they open and give them back as they close.
- **Every native shell field is `required`** (AX-109).
- **A text field's border is darker than the other borders** (`Ink.field`, 3:1 on the page and on a chosen row).
- **Motion stops** when the OS asks for less of it or when the Animations switch is off, either one; there is no third setting.
- **The node's name in the bar holds still** ("Node: in sync") and its height is the description, so an adapter is not told a new title each block.
- **The node's dot breathes only while the node is reached for.** While it answers, and where it cannot be reached, it is a still disc, so a window in front draws nothing at idle.
- **A window has two chords of its own.** ⌘⇧↩ (Ctrl+Shift+Enter) fills the window in front. ⌘⇧M (Ctrl+Shift+M) holds it: the arrows move it 8 px (32 with Shift), Alt with the arrows sizes it from its right and bottom edges by the same steps, Return or Space keeps it, Esc puts it back, and anything else keeps it. Shift+Return on a bar tab shows its program in the window in front. Help lists all three, and Search offers the first two, so AX-114 holds them to their chords.

### 3.1 What a person asked of their OS

Settled on 2026-12-24 (task 2074).

Someone who told their computer or phone once that they need less motion or more contrast finds the app that way when they open it, and it follows them when they change it, without finding the app's own settings. A contrast chosen in the app is the more particular word, so it wins, and taking it back follows the OS again. Motion has no such choice: the Animations switch only turns it off, so either one stops it (§3).

- **One reader.** Each gpui platform reads its OS and says the change (`App::accessibility_preferences`, `on_accessibility_preferences_change`). Nothing else in the app asks an OS.
- **One place each puts it in force.** Motion: gpui's own flag, which `gpui_base` keeps at what the OS asks and everything that moves reads. Contrast: `Prefs::drawn_look`. Its Standard means as the OS asks, and is drawn at Crisp when it asks for more; Soft and Crisp are choices. Everything drawn takes the look from there, a view's colours with the shell's, so nothing that draws reads the wish itself.
- **Settings says when the wish is in force**, on the Contrast and Animations rows, so nobody looks for a switch that is not the reason.

| OS | less motion | more contrast |
|---|---|---|
| macOS | Accessibility › Display › Reduce motion | Accessibility › Display › Increase contrast |
| iOS | Accessibility › Motion › Reduce Motion | Accessibility › Display & Text Size › Increase Contrast |
| Android | Accessibility › Remove animations | High contrast text, or, from Android 14, a contrast above the standard one |
| Linux | the settings portal's `reduced-motion`; with a portal from before it, GNOME's Animation Effects | the settings portal's `contrast` |
| A browser | `prefers-reduced-motion: reduce` | `prefers-contrast: more` |
