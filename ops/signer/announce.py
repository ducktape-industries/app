#!/usr/bin/env python3
# The words of a stable release's announcement, `announce.py <notes.json> <channel file> <offered.json> <room> <publish.json>`: the release the signed channel file names (its sequence and display) and the notes ops/release-notes.py wrote, as one post with each note and its deploy details in that post's thread, asked of the signer as publish.json posts (core ops/README.md § Signing on a Mac).
# offered.json has the sequence the mirror offered as it came to this release (r2-mirror.sh). An older one is the release this one replaced, and the notes are those since it: notes.json starts at the one offered as the notes were gathered, and another may have gone out while this one was built. This release's own means that the mirror was run again over it, and the notes stand as gathered. A newer one means that this release is offered to nobody, and its notes went out with that one.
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
    text = [f"**{LABEL} {display}: what's new**", *(f"• {note}" for change in noted for note in change["notes"])]
    details = [
        "**Deploy details**",
        f"• Release: release/stable/{sequence}",
        f"• Since: release/stable/{previous.get('sequence')}, `{previous.get('commit')}`",
        f"• Changes: {', '.join(change['change'] for change in noted)}",
        *([f"• Left out, release note none: {', '.join(quiet)}"] if quiet else []),
        "• Rollback: the previous stable release above",
    ]
    return [
        {"id": root, "room": room, "text": "\n".join(text)},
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
