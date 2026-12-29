#!/usr/bin/env python3
# Tests for ops/release-notes.py: a stable release's notes read from a shallow checkout of HEAD whose origin holds the release/stable/<sequence> tags, as a dispatch's checkout is, against the channel file of the release offered now; run with `python3 ops/release-notes-test.py`.
import http.server
import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "release-notes.py"


def git(cwd, *args, env=None):
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True, env=env).stdout.strip()


def said(notes):
    return [(change["change"], change["notes"]) for change in notes["changes"]]


class Origin:
    def __init__(self, root):
        self.root = root
        self.repo = root / "origin"
        self.repo.mkdir()
        git(self.repo, "init", "-q", "-b", "main")
        git(self.repo, "config", "user.email", "t@t")
        git(self.repo, "config", "user.name", "t")
        self.time = 1792000000
        self.commit("app: the first commit")

    def commit(self, message):
        self.time += 100
        stamp = f"@{self.time} +0000"
        env = {**os.environ, "GIT_AUTHOR_DATE": stamp, "GIT_COMMITTER_DATE": stamp}
        (self.repo / "n").write_text(str(self.time))
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", message, env=env)
        return git(self.repo, "rev-parse", "HEAD")

    def change(self, number, title, *body):
        return self.commit("\n".join([f"{title} (change {number})", "", "What it does.", *body]))

    def release(self):
        git(self.repo, "tag", "-a", f"release/stable/{self.time}", "-m", "record")
        return self.time, git(self.repo, "rev-parse", "HEAD")

    def offer(self, sequence):
        offered = self.root / "stable.json"
        offered.write_text(json.dumps({"manifest": json.dumps({"sequence": sequence}), "signature": "00"}))
        return offered.as_uri()

    def checkout(self, depth=1):
        work = Path(tempfile.mkdtemp(dir=self.root))
        git(self.root, "init", "-q", str(work))
        git(work, "config", "maintenance.auto", "false")
        git(work, "remote", "add", "origin", self.repo.as_uri())
        head = git(self.repo, "rev-parse", "HEAD")
        git(work, "fetch", "-q", f"--depth={depth}", "origin", head)
        git(work, "checkout", "-q", "--detach", "FETCH_HEAD")
        return work

    def notes(self, offered, **env):
        out = self.root / "out"
        ran = subprocess.run([sys.executable, str(SCRIPT), offered, str(out)], cwd=self.checkout(), capture_output=True, text=True,
                             env={**os.environ, **env})
        return ran, (json.loads((out / "notes.json").read_text()) if ran.returncode == 0 else None)


class ReleaseNotes(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.origin = Origin(Path(self.temp.name))

    def tearDown(self):
        self.temp.cleanup()

    def test_the_notes_are_every_change_since_the_offered_release_newest_first_none_said_by_none(self):
        self.origin.change(1, "host: the first change", "Release note: The first change.")
        sequence, commit = self.origin.release()
        made = {}
        made[2] = self.origin.change(2, "host: a long press opens the menu", "Release note: A long press on a message opens its menu (J-254).")
        made[3] = self.origin.change(3, "ci: fetch cmake", "Release note: none")
        made[4] = self.origin.change(4, "phone: the OS edit menu over a selection")
        made[5] = self.origin.change(5, "host: pictures drawn at the window's pixels", "Release note: Pictures cost less memory.")
        ran, notes = self.origin.notes(self.origin.offer(sequence))
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(notes, {
            "previous": {"sequence": sequence, "commit": commit},
            "headline": None,
            "when": {},
            "changes": [
                {"change": "5", "commit": made[5], "sequence": self.origin.time, "notes": ["Pictures cost less memory."]},
                {"change": "4", "commit": made[4], "sequence": self.origin.time - 100, "notes": ["phone: the OS edit menu over a selection"]},
                {"change": "3", "commit": made[3], "sequence": self.origin.time - 200, "notes": []},
                {"change": "2", "commit": made[2], "sequence": self.origin.time - 300, "notes": ["A long press on a message opens its menu."]},
            ],
        })

    def test_a_change_that_holds_others_says_each_of_their_notes(self):
        offered, _ = self.origin.release()
        self.origin.change(1, "host: three in one", "Release note: One.", "Release note: none", "Release note: Two.")
        self.origin.change(2, "ci: two in one", "Release note: none", "Release note: None.")
        ran, notes = self.origin.notes(self.origin.offer(offered))
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(said(notes), [("2", []), ("1", ["One.", "Two."])])

    def test_none_with_its_reason_is_no_note_and_a_sentence_of_none_of_is_one(self):
        offered, _ = self.origin.release()
        self.origin.change(1548, "An address of Settings opens in a browser again (task 2749)", "Release note: none (no release holds the break).")
        self.origin.change(2, "ci: a rule", "Release note: None, since only the tests move.")
        self.origin.change(3, "host: notices", "Release note: None of your notices ring twice any more.")
        ran, notes = self.origin.notes(self.origin.offer(offered))
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(said(notes), [("3", ["None of your notices ring twice any more."]), ("2", []), ("1548", [])])

    def test_releases_tagged_since_the_offered_one_and_never_offered_keep_their_notes(self):
        self.origin.change(1, "host: one", "Release note: One.")
        offered, _ = self.origin.release()
        self.origin.change(2, "host: two", "Release note: Two.")
        self.origin.release()
        self.origin.change(3, "host: three", "Release note: Three.")
        ran, notes = self.origin.notes(self.origin.offer(offered))
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual((notes["previous"]["sequence"], said(notes)), (offered, [("3", ["Three."]), ("2", ["Two."])]))

    def test_an_offered_release_deeper_than_one_fetch_is_reached(self):
        sequence, _ = self.origin.release()
        for number in range(1, 150):
            self.origin.change(number, f"host: change {number}", "Release note: none")
        self.origin.change(150, "host: the last change", "Release note: The last change.")
        ran, notes = self.origin.notes(self.origin.offer(sequence))
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual((said(notes)[0], len(notes["changes"])), (("150", ["The last change."]), 150))

    def test_head_already_offered_has_nothing_new_to_say(self):
        self.origin.change(1, "host: one", "Release note: One.")
        sequence, commit = self.origin.release()
        ran, notes = self.origin.notes(self.origin.offer(sequence))
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual((notes["previous"]["commit"], notes["changes"]), (commit, []))

    def test_what_the_dispatch_says_of_the_release_goes_with_its_notes(self):
        offered, _ = self.origin.release()
        self.origin.change(1603, "host: earlier mail", "Release note: A new device opens your earlier mail and chats.")
        self.origin.change(1604, "ci: a rule", "Release note: none")
        headline, when = "A new device opens your earlier mail by itself.", {"1603": "Email now, Chat from 30 December"}
        for payload, words in (({"headline": headline, "when": when}, (headline, when)), ({"headline": headline}, (headline, {})), ({"when": when}, (None, when))):
            ran, notes = self.origin.notes(self.origin.offer(offered), DISPATCH_PAYLOAD=json.dumps({"since": offered, **payload}))
            self.assertEqual(ran.returncode, 0, ran.stderr)
            self.assertEqual((notes["headline"], notes["when"]), words)

    def test_words_of_a_dispatch_that_waited_while_another_release_went_out_stand_only_where_they_still_hold(self):
        read, _ = self.origin.release()
        self.origin.change(1603, "host: earlier mail", "Release note: A new device opens your earlier mail and chats.")
        told, _ = self.origin.release()
        self.origin.change(1605, "host: rooms", "Release note: Rooms open at once.")
        words = {"since": read, "headline": "A new device opens your earlier mail by itself.", "when": {"1603": "Email now", "1605": "On Linux from 30 December"}}
        ran, notes = self.origin.notes(self.origin.offer(told), DISPATCH_PAYLOAD=json.dumps(words))
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual((notes["headline"], notes["when"], said(notes)), (None, {"1605": "On Linux from 30 December"}, [("1605", ["Rooms open at once."])]))

    def test_a_dispatch_whose_words_do_not_read_gathers_nothing(self):
        offered, _ = self.origin.release()
        self.origin.change(1603, "host: earlier mail", "Release note: A new device opens your earlier mail and chats.")
        self.origin.change(1604, "ci: a rule", "Release note: none")
        keys = 'holds "since", "headline" and "when", and nothing else'
        for payload, refused in (
            ("Earlier mail opens by itself.", "is not JSON"),
            ('["Earlier mail opens by itself."]', keys),
            ({"headlines": "Earlier mail opens by itself."}, keys),
            ('{"headline": "Earlier mail opens by itself."}', "since is the sequence of the stable release its words follow"),
            ({"since": str(offered)}, "since is the sequence of the stable release its words follow"),
            ({"since": offered + 1}, f"no tag release/stable/{offered + 1}"),
            ({"headline": "One.\nTwo."}, "headline is one line of text"),
            ({"headline": ""}, "headline is one line of text"),
            ({"when": "soon"}, "gives a change's number one line of text"),
            ({"when": {"1603": None}}, "gives a change's number one line of text"),
            ({"when": {"1604": "soon"}}, f"says when of 1604, and the changes with a note since release/stable/{offered} are 1603"),
        ):
            with self.subTest(payload):
                words = payload if isinstance(payload, str) else json.dumps({"since": offered, **payload})
                ran, _ = self.origin.notes(self.origin.offer(offered), DISPATCH_PAYLOAD=words)
                self.assertNotEqual(ran.returncode, 0)
                self.assertIn(refused, ran.stderr)
                self.assertFalse((Path(self.temp.name) / "out" / "notes.json").exists())

    def test_an_offered_release_with_no_tag_is_refused(self):
        self.origin.change(1, "host: one", "Release note: One.")
        ran, _ = self.origin.notes(self.origin.offer(1791000000))
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("no tag release/stable/1791000000", ran.stderr)

    def test_with_no_stable_release_offered_there_is_nothing_to_say(self):
        self.origin.change(1, "host: one", "Release note: One.")
        empty = Path(self.temp.name) / "empty"
        empty.mkdir()
        handler = lambda *args: http.server.SimpleHTTPRequestHandler(*args, directory=str(empty))
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        ran, notes = self.origin.notes(f"http://127.0.0.1:{server.server_port}/app/stable.json")
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(notes, {"previous": None, "headline": None, "when": {}, "changes": []})


if __name__ == "__main__":
    unittest.main()
