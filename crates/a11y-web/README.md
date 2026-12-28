# ducktape-a11y-web

A browser's screen reader reads the page and nothing a canvas shows, and gpui draws everything on one canvas. This crate keeps the window's AccessKit tree on the page as elements, each lying over what it tells of, so a reader reads, moves through, types in and presses the window as it does any page. It is AccessKit's adapter for a page, beside the ones it has for macOS, Linux and Windows, and `vendor/gpui-web` runs it (`vendor/gpui-web/src/a11y.rs`). It knows no gpui and no ducktape.

- `src/page.rs` works out what the page holds and what each update of the tree changes of it. It needs no browser, so its tests run natively and read the page as text.
- `src/aria.rs` says which ARIA role each AccessKit role is, and what a node says of itself in ARIA's attributes.
- `src/dom.rs` writes that over the canvas, and hears what a reader does to it. Its tests run in headless Chrome.

## Who turns it on

A browser never tells a page that a reader is there, and keeping the page costs about a third more work a frame while a full chat scrolls. So nothing is kept until the app says so (`ScreenReader` in `vendor/gpui-web/src/a11y.rs`). How the person says it to the app is in `crates/web-shell/README.md`, Screen readers.

## What stands where

A node is an element, and what stands in it stands in that element. These are the exceptions, each because of how ARIA or a browser tells of a role:

- **A control is one thing.** ARIA reads a button, a tab, a row of a list, a switch and their like by name and tells of nothing in them. So such a node is an element with its name and no children. Where something in it can be pressed or takes the keys itself, a bare element holds both: the control's face, and beside it what can be pressed.
- **A name is heard once.** gpui names a node that its view gave no name by the words in it. Where those words stand in it as elements, the name is left out, or a reader would hear them twice. The row that arrows walk to in a tree or a menu keeps its name, since a browser would make one up from every button in it. So does whatever ARIA calls by what it holds, a row, a cell or a heading, once it holds a button or a field: a room was called "#founders Move up Move down" by two that a reader alone is offered.
- **A link in a text stands where its words do.** A text with links is one name with the links under it. It is cut where they stand.
- **A list whose rows open is a tree.** ARIA has nothing but a tree's rows say whether they are open.
- **What a screen offers to a reader alone is a button.** ARIA has nothing for a node's custom actions, as "Message actions" on a message. Each is a button after the node, one pixel large and beside the last, since an iPhone presses what lies at a point.
- **A place and a level are counted from 1.** AccessKit holds a level, a place in a set, a row and a column from 0, and says how large a set is on what holds it too. ARIA counts from 1 and says the size on each row alone, -1 where a row says its place and nobody knows the size yet.
- **What a dialog covers is out of reach** (`inert`), and a dialog says it is one that covers (`aria-modal`).
- **A hidden node is no element.**

## What has the keys

The browser's focus follows gpui's. It goes to the element of the node that has it, save where text is typed. What is typed, an input method's composition included, must go to gpui's one hidden field, and moving that field or its focus would break a composition off. So the field stays as it is and says what the typed field would: its name, value and state, and which row of a list its keys choose (`aria-activedescendant`). The typed field's own element holds it (`aria-owns`), so a reader finds it in its place.

A browser tells its reader of a focus that comes to another element, and not that the element which has it is now called something else. Nor does it tell of a focus that leaves an element and is back at once: Chromium compares what has it from one frame to the next. So the hidden field is one of two elements. Where gpui's focus goes from one field to another, the second element becomes the hidden field, is given the name of the field it stands for and takes the focus from the first, and a reader says the field it came to. A composition ends with that, and it was the other field's. While one field is typed in, the element stays the same.

The two are kept by `vendor/gpui-web/src/ime_mirror.rs`, and this crate knows only the one that is the hidden field now (`TypingField`). The other waits: it is empty, hidden from a reader and no stop of Tab's. The focus goes from one to the other in one step, for a phone may close its keyboard for a focus that is on no field. The one it left is put away after that, for Chromium goes on showing a reader what is hidden while it has the focus.

A phone opens its keyboard for a focus that comes within the press, so a pressed field gets it there, before gpui has answered: the hidden field stands for it already, as the other element where another field was typed in, and then the keyboard is asked for (`open_keyboard`). It stays empty until gpui's focus is on that field, since until then the words at hand are those of the field before, and a reader would say them as the new one's. A computer has no keyboard to open. There a press waits for gpui's focus, and a reader hears the field and its words at once. Whatever else gives the hidden field the focus, it says what it is as the focus comes. Chromium never again hides from a reader what had the focus while it was hidden, and the field stayed on the page without a name after the one typed in was gone.

What the hidden field holds is for `vendor/gpui-web/src/ime_mirror.rs` to write, and it writes after a key or a pointer. A screen that opens with the keys in a field is neither, nor is a reader's press on Send, which empties the field it was typed in. So whenever the typed field is another or holds other words, the adapter asks for them to be written, once the focus is where they go and gpui's is there too.

Where gpui's focus is nowhere, the browser's is on the page as a whole, and a reader goes to its top. That is right for a screen that has come. When a dialog closes, the screen is the one a reader left, and most of a phone's have no focus to give back. So the browser's goes back to the last thing the reader pressed outside a dialog, a message's "Message actions" say, and stays there until gpui's focus is somewhere or that thing is gone. It is kept through any number of dialogs, one that came by itself as well, and forgotten with its element, so a later screen that draws it again starts at the top.

A focus that gpui moved asks gpui nothing back. It may move in the middle of a frame. What has it may come on the next frame, with the words beside it (What is spoken unasked), and the browser's focus goes to it then.

A field whose text is hidden is told by its length. The hidden field itself is a plain one, so a reader that speaks each letter as it is typed speaks a password's too.

## Whose press it is

The elements lie over the canvas, so a sighted person's mouse and finger come down on them. Whoever draws the canvas hears these from the overlay as it does from the canvas, and a click after them is no reader's. A reader's press reaches the page in one of three ways:

| who | what the page gets | what is done |
|---|---|---|
| Chromium, for any reader | a mouse's press and click, with no pressure, which a mouse always has | the press is kept from the canvas; the click is the element's |
| Safari and Firefox on a computer | a click alone | the click is the element's |
| VoiceOver on an iPhone | a touch at the element's middle, and then a click | the canvas hears a finger there, and the click is dropped |

Whoever draws the canvas cancels the end of a touch, and then no click follows it. But a browser sends the end of a touch to the element it began on, and when the press took that element off the page (Back, a tab), nobody hears the end and the click comes to whatever stands there now. So a click after a finger whose end was not heard here is dropped, as the one after a mouse is; once the end was heard, the next click is a reader's.

The button of a custom action is where nothing is drawn, so a touch that comes down on it is a reader's: it is kept from the canvas, and the click is the button's.

A press goes to the node pressed, or to the nearest around it that takes one. A field takes its own, though the box it stands in may take presses too. On a field of a touch screen it opens the keyboard within the press, since a browser opens one at no other time. From then on the hidden field stands for the pressed one, until gpui's focus or the reader's goes somewhere: a view may give the field the focus later than the press, and without this the keyboard would close in between.

## Scrolling

A browser brings an element into sight by scrolling what it is in, and tells nobody else. So a scroller scrolls on the page too: it is as long as gpui can scroll, as far as anyone knows, and stands where gpui's stands. A scroll made on the page is asked of gpui (`ScrollToPoint`), and where gpui did not go as far, the page goes back to where gpui is.

gpui tells of the rows in sight and a few around them, and not of how far it has scrolled. The page counts that from where the rows it knows move to.

## What is spoken unasked

A browser speaks what comes to stand in a status, an alert or a log that is there already, wherever its reader reads. So one that comes later is made empty and gets its words on the next frame, and what is there when the reader comes is not spoken. What is there is the first tree that holds anything: gpui answers a reader with its root alone, and tells of the window with its next frame.

Two such things no browser speaks: a status in a button ("Copied"), which ARIA tells nothing of, and one behind a dialog, which is out of reach. So their words go to an element of the page's own, each time in a new element there, since a browser leaves out words that are put where the same words stand. That element takes no room among the others: they lie over what is drawn whatever it holds, and an iPhone's reader presses where they lie. What stood there before the dialog came is not spoken as it comes, and nothing is spoken of a log behind one: its words are all it ever said, not what came to it. The topmost dialog holds that element (`aria-owns`): some browsers tell of nothing outside a dialog that covers.

When a dialog goes, a browser tells its reader of all it covered as if that had just come: Chromium tells of the words of each as inserted, those that stood there before the dialog too. So what no browser speaks is quiet: its `aria-live` is off, and an alert is a status, since an alert is spoken for its role alone. It stays quiet once the dialog is gone. When it has new words it is live again and gets them as one that comes later does, empty first. Two keep what stands in them: a log, which would say all its lines again, and one with the keys in it, which would lose them.
