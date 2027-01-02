#!/usr/bin/env python3
# The words of a stable release's announcement, `announce.py <notes.json> <channel file> <offered.json> <room> <publish.json>`: the release the signed channel file names (its sequence and display) and the notes ops/release-notes.py wrote, as one post, one sentence over a card with each note, and its deploy details in that post's thread, asked of the signer as publish.json posts (core ops/README.md § Signing on a Mac).
# offered.json has the sequence the mirror offered as it came to this release (r2-mirror.sh). An older one is the release this one replaced, and the notes are those since it: notes.json starts at the one offered as the notes were gathered, and another may have gone out while this one was built. This release's own means that the mirror was run again over it, and the notes stand as gathered. A newer one means that this release is offered to nobody, and its notes went out with that one.
# The sentence is the headline whoever dispatched the release gave it, as long as the card holds every note it was written over, and else counts the notes. The card is a json-render screen (programs crates/lib/screens/json-render), which a room draws and nothing on the way here checks: its shape is fixed, and only words go into it. A note the dispatch gave a `when` stands in a table of its own under the others, since a column beside every note would leave long ones half a phone's width. A release with a single note is a sentence alone.
# A sequence is a commit's time, which two changes that landed together share: the notes then count from the earlier of them, so that none is lost.
# A release with no notes, or offered to nobody, asks for nothing. Each post's id names the release's sequence, so a rerun posts nothing twice.
import json
import sys
from pathlib import Path

LABEL = "Desktop stable"


def since(notes, offered):
    previous, changes = notes["previous"] or {}, notes["changes"]
    if offered != previous.get("sequence"):
        for place in reversed(range(len(changes))):
            if changes[place]["sequence"] == offered:
                return changes[place], changes[:place]
    return previous, changes


def table(columns, rows):
    return {"type": "Table", "props": {"columns": columns, "rows": rows}, "children": []}


def card(title, told):
    here = [[note] for note, when in told if not when]
    later = [[note, when] for note, when in told if when]
    tables = {}
    if here:
        tables["new"] = table(["What's new"], here)
    if later:
        tables["later"] = table(["Not everywhere yet", "When"], later)
    release = {"type": "Card", "props": {"title": title}, "children": list(tables)}
    screen = {"root": "release", "elements": {"release": release, **tables}}
    return f"```json-render\n{json.dumps(screen, ensure_ascii=False)}\n```"


def announced(title, headline, told):
    if len(told) == 1:
        [(note, when)] = told
        return f"**{title}:** {headline or note}" + (f"\n\nWhen: {when}" if when else "")
    sentence = headline or f"A new version of the desktop app is out, with {len(told)} changes."
    return f"{sentence}\n\n{card(title, told)}"


def posts(notes, manifest, offered, room):
    sequence, display = manifest["sequence"], manifest["release"]["display"]
    if offered > sequence:
        return []
    previous, changes = since(notes, offered) if offered < sequence else (notes["previous"] or {}, notes["changes"])
    noted = [change for change in changes if change["notes"]]
    quiet = [change["change"] for change in changes if not change["notes"]]
    if not noted:
        return []
    root = f"release-stable-{sequence}"
    headline, when = notes.get("headline") if changes == notes["changes"] else None, notes.get("when", {})
    told = [(note, when.get(change["change"])) for change in noted for note in change["notes"]]
    details = [
        "**Deploy details**",
        f"• Release: release/stable/{sequence}",
        f"• Since: release/stable/{previous.get('sequence')}, `{previous.get('commit')}`",
        f"• Changes: {', '.join(change['change'] for change in noted)}",
        *([f"• Left out, release note none: {', '.join(quiet)}"] if quiet else []),
        "• Rollback: the previous stable release above",
    ]
    return [
        {"id": root, "room": room, "text": announced(f"{LABEL} {display}", headline, told)},
        {"id": f"{root}-details", "room": room, "text": "\n".join(details), "under": root},
    ]


def main():
    notes_path, channel_file, offered_path, room, publish = sys.argv[1:]
    if not room.strip():
        sys.exit("announce: the job names no room in env ROOM")
    manifest = json.loads(json.loads(Path(channel_file).read_text())["manifest"])
    offered = json.loads(Path(offered_path).read_text())["sequence"]
    wanted = posts(json.loads(Path(notes_path).read_text()), manifest, offered, room)
    if wanted:
        Path(publish).write_text(json.dumps({"posts": wanted}))
    print(f"announce: {len(wanted)} posts asked in {room}")


if __name__ == "__main__":
    main()
