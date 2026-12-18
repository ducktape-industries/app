#!/usr/bin/env python3
# The words of a stable release's announcement, `announce.py <notes.json> <channel file> <room> <publish.json>`: the release the signed channel file names (its sequence and display) and the notes ops/release-notes.py wrote since the release offered before it, as one post with each note and its deploy details in that post's thread, asked of the signer as publish.json posts (core ops/README.md § Signing on a Mac).
# A release with no notes asks for nothing. Each post's id names the release's sequence, so a rerun or the switch of a held release posts nothing twice.
import json
import sys
from pathlib import Path

LABEL = "Desktop stable and TestFlight"


def posts(notes, manifest, room):
    if not notes["notes"]:
        return []
    sequence, display = manifest["sequence"], manifest["release"]["display"]
    root = f"release-stable-{sequence}"
    text = [f"**{LABEL} {display}: what's new**", *(f"• {row['note']}" for row in notes["notes"])]
    previous = notes["previous"] or {}
    details = [
        "**Deploy details**",
        f"• Release: release/stable/{sequence}",
        f"• Since: release/stable/{previous.get('sequence')}, `{previous.get('commit')}`",
        f"• Changes: {', '.join(row['change'] for row in notes['notes'])}",
        *([f"• Left out, release note none: {', '.join(notes['quiet'])}"] if notes["quiet"] else []),
        "• Rollback: the previous stable release above",
    ]
    return [
        {"id": root, "room": room, "text": "\n".join(text)},
        {"id": f"{root}-details", "room": room, "text": "\n".join(details), "under": root},
    ]


def main():
    notes_path, channel_file, room, publish = sys.argv[1:]
    if not room.strip():
        sys.exit("announce: the job names no room in env ROOM")
    manifest = json.loads(json.loads(Path(channel_file).read_text())["manifest"])
    wanted = posts(json.loads(Path(notes_path).read_text()), manifest, room)
    if wanted:
        Path(publish).write_text(json.dumps({"posts": wanted}))
    print(f"announce: {len(wanted)} posts asked in {room}")


if __name__ == "__main__":
    main()
