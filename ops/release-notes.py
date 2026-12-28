#!/usr/bin/env python3
# A stable release's notes, `ops/release-notes.py <offered> <out>`: what changed since the stable release installed apps are offered now (the channel file at the url <offered>, its release the `release/stable/<sequence>` tag origin lists), each first-parent commit from HEAD back to it (fetched as deep as reaching it takes) giving its `Release note:` lines, its title when it has none. A line that starts with `none` is no note, whatever it says after that (`none (tests)`), save a sentence of `none of`.
# It writes notes.json (that offered release and each change since, with its commit, the sequence a release of it has and its notes, newest first); the signer's announce tool (ops/signer/announce.sh) posts the notes under the release the linux job's plan.json names, from the release the mirror offered before it on, which can be newer than the one offered as this ran. release-notes-test.py tests it.
import json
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
            return oid
    sys.exit(f"release-notes: the mirror offers stable {sequence}, and origin has no tag release/stable/{sequence}")


def reach(head, commit):
    depth = DEEPEN
    while not known("merge-base", "--is-ancestor", commit, head):
        if git("rev-parse", "--is-shallow-repository") != "true":
            sys.exit(f"release-notes: {commit}, the stable release offered now, is not on HEAD's history")
        git("fetch", "--quiet", f"--depth={depth}", "origin", head)
        depth *= 2


def notes_of(message):
    subject, *body = message.splitlines() or [""]
    matched = CHANGE.match(subject)
    title, change = (matched.group(1), matched.group(2)) if matched else (subject, None)
    lines = [line[len(NOTE):].strip() for line in body if line.startswith(NOTE)]
    said = [JOB_MARK.sub("", line).strip() for line in lines if line] or [JOB_MARK.sub("", title).strip()]
    return change, [note for note in said if not NO_NOTE.match(note)]


def main():
    url, out = sys.argv[1], Path(sys.argv[2])
    head = git("rev-parse", "HEAD")
    sequence = offered(url)
    before = None if sequence is None else {"sequence": sequence, "commit": released(sequence)}
    changes = []
    if before is not None and before["commit"] != head:
        reach(head, before["commit"])
        for commit in git("rev-list", "--first-parent", f"{before['commit']}..HEAD").splitlines():
            landed, message = git("show", "-s", "--format=%ct%n%B", commit).split("\n", 1)
            change, notes = notes_of(message)
            changes.append({"change": change or commit[:8], "commit": commit, "sequence": int(landed), "notes": notes})
    out.mkdir(parents=True, exist_ok=True)
    (out / "notes.json").write_text(json.dumps({"previous": before, "changes": changes}, indent=2) + "\n")
    print(f"release-notes: {sum(len(change['notes']) for change in changes)} notes of {len(changes)} changes since {before}")


if __name__ == "__main__":
    main()
