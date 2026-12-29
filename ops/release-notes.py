#!/usr/bin/env python3
# A stable release's notes, `ops/release-notes.py <offered> <out>`: what changed since the stable release installed apps are offered now (the channel file at the url <offered>, its release the `release/stable/<sequence>` tag origin lists), each first-parent commit from HEAD back to it (fetched as deep as reaching it takes) giving its `Release note:` lines, its title when it has none. A line that starts with `none` is no note, whatever it says after that (`none (tests)`), save a sentence of `none of`.
# Whoever dispatches the release has read what is in it, and may say in the dispatch's payload (DISPATCH_PAYLOAD, forge-ci's), as JSON, what no change can say of the whole: `headline`, the one sentence that matters most, and `when`, by change number, for a note that does not hold yet for everybody who has the release. Either may be left out. With them stands `since`, the sequence of the release those words follow, because another may go out before this one's run starts: the headline was then written over notes already told and is left out, and so is the `when` of a change told since. A payload that does not read so, or a `when` of a change that had no note as it was written, is refused, and publish waits on this, so that no release is tagged whose announcement can't be made.
# It writes notes.json (that offered release, those words, and each change since, with its commit, the sequence a release of it has and its notes, newest first); the signer's announce tool (ops/signer/announce.sh) posts the notes under the release the linux job's plan.json names, from the release the mirror offered before it on, which can be newer than the one offered as this ran. release-notes-test.py tests it.
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

TAGS = "refs/tags/release/stable/"
NOTE = "Release note:"
CHANGE = re.compile(r"^(.*) \(change (\d+)\)$")
JOB_MARK = re.compile(r"\s*\([Jj]-\d+[^()]*\)")
NO_NOTE = re.compile(r"none\b(?!\s+of\b)", re.IGNORECASE)
DEEPEN = 64


def git(*args):
    ran = subprocess.run(["git", *args], capture_output=True, text=True)
    if ran.returncode != 0:
        sys.exit(f"release-notes: git {' '.join(args)} exited {ran.returncode}: {ran.stderr.strip()}")
    return ran.stdout.strip()


def known(*args):
    return subprocess.run(["git", *args], capture_output=True).returncode == 0


def offered(url):
    request = urllib.request.Request(url, headers={"User-Agent": "ducktape-app-release-notes"})
    try:
        with urllib.request.urlopen(request) as answer:
            return json.loads(json.loads(answer.read())["manifest"])["sequence"]
    except urllib.error.HTTPError as failed:
        if failed.code == 404:
            return None
        sys.exit(f"release-notes: {url} answered {failed.code}, so the release offered now is unknown")
    except (OSError, ValueError, KeyError) as failed:
        sys.exit(f"release-notes: {url} gave no channel file ({failed}), so the release offered now is unknown")


def released(sequence):
    peeled = f"{TAGS}{sequence}^{{}}"
    for row in git("ls-remote", "origin", f"{TAGS}*").splitlines():
        oid, name = row.split("\t")
        if name == peeled:
            return {"sequence": sequence, "commit": oid}
    sys.exit(f"release-notes: origin has no tag release/stable/{sequence}")


def reach(head, release):
    depth = DEEPEN
    while not known("merge-base", "--is-ancestor", release["commit"], head):
        if git("rev-parse", "--is-shallow-repository") != "true":
            sys.exit(f"release-notes: {release['commit']}, stable release {release['sequence']}, is not on HEAD's history")
        git("fetch", "--quiet", f"--depth={depth}", "origin", head)
        depth *= 2


def notes_of(message):
    subject, *body = message.splitlines() or [""]
    matched = CHANGE.match(subject)
    title, change = (matched.group(1), matched.group(2)) if matched else (subject, None)
    lines = [line[len(NOTE):].strip() for line in body if line.startswith(NOTE)]
    said = [JOB_MARK.sub("", line).strip() for line in lines if line] or [JOB_MARK.sub("", title).strip()]
    return change, [note for note in said if not NO_NOTE.match(note)]


def is_line(words):
    return isinstance(words, str) and words.strip() != "" and len(words.splitlines()) == 1


def changes_since(head, release):
    reach(head, release)
    changes = []
    for commit in git("rev-list", "--first-parent", f"{release['commit']}..{head}").splitlines():
        landed, message = git("show", "-s", "--format=%ct%n%B", commit).split("\n", 1)
        change, notes = notes_of(message)
        changes.append({"change": change or commit[:8], "commit": commit, "sequence": int(landed), "notes": notes})
    return changes


def noted(changes):
    return [change["change"] for change in changes if change["notes"]]


def dispatched(payload):
    if not payload.strip():
        return None
    try:
        words = json.loads(payload)
    except ValueError as failed:
        sys.exit(f"release-notes: the dispatch's payload is not JSON ({failed})")
    if not isinstance(words, dict) or set(words) - {"since", "headline", "when"}:
        sys.exit('release-notes: the dispatch\'s payload holds "since", "headline" and "when", and nothing else')
    since, headline, when = words.get("since"), words.get("headline"), words.get("when", {})
    if type(since) is not int:
        sys.exit("release-notes: the payload's since is the sequence of the stable release its words follow")
    if headline is not None and not is_line(headline):
        sys.exit("release-notes: the payload's headline is one line of text")
    if not isinstance(when, dict) or not all(is_line(said) for said in when.values()):
        sys.exit("release-notes: the payload's when gives a change's number one line of text")
    return since, headline, when


def still_said(words, head, before, changes):
    if words is None:
        return None, {}
    since, headline, when = words
    read = noted(changes_since(head, released(since)))
    strangers = sorted(set(when) - set(read))
    if strangers:
        sys.exit(f"release-notes: the payload says when of {', '.join(strangers)}, and the changes with a note since release/stable/{since} are {', '.join(read) or 'none'}")
    if before is None or since != before["sequence"]:
        print(f"release-notes: the payload's words follow release/stable/{since}, which is not the release offered now, so no headline is said")
        headline = None
    return headline, {change: said for change, said in when.items() if change in noted(changes)}


def main():
    url, out = sys.argv[1], Path(sys.argv[2])
    words = dispatched(os.environ.get("DISPATCH_PAYLOAD", ""))
    head, sequence = git("rev-parse", "HEAD"), offered(url)
    before = None if sequence is None else released(sequence)
    changes = [] if before is None else changes_since(head, before)
    headline, when = still_said(words, head, before, changes)
    out.mkdir(parents=True, exist_ok=True)
    (out / "notes.json").write_text(json.dumps({"previous": before, "headline": headline, "when": when, "changes": changes}, indent=2) + "\n")
    since = "no stable release" if before is None else f"release/stable/{sequence}"
    print(f"release-notes: {sum(len(change['notes']) for change in changes)} notes of {len(changes)} changes since {since}")


if __name__ == "__main__":
    main()
