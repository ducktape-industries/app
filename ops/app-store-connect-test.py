#!/usr/bin/env python3
# Runs `ops/app-store-connect.swift beta` with its one call to Apple played here, and holds what it asks Apple in each state a build can be in (phone/README.md, External testers). On a Mac: `python3 -B ops/app-store-connect-test.py`.
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
EXTERNAL = REPO / "phone" / "ios" / "testflight" / "external.json"
ASKS_APPLE = "try await URLSession.shared.data(for: request)"
PLAYED = """
func played(_ request: URLRequest) throws -> (Data, URLResponse) {
    let play = URL(fileURLWithPath: environment("PLAY"))
    let path = request.url!.path.replacingOccurrences(of: "/v1/", with: "")
    var answer: Any = ["id": "made"]
    if request.httpMethod == "GET" {
        let inReview = request.url!.query?.contains("betaReviewState") == true
        let answers = try JSONSerialization.jsonObject(with: Data(contentsOf: play.appendingPathComponent("answers"))) as! [String: Any]
        answer = answers[inReview ? "in review" : path] ?? [Any]()
    } else {
        let body = try JSONSerialization.jsonObject(with: request.httpBody!) as! [String: Any]
        let wrote = try FileHandle(forWritingTo: play.appendingPathComponent("wrote"))
        try wrote.seekToEnd()
        try wrote.write(contentsOf: JSONSerialization.data(withJSONObject: [request.httpMethod!, path, body["data"]!]) + Data("\\n".utf8))
    }
    let response = HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!
    return (try JSONSerialization.data(withJSONObject: ["data": answer]), response)
}
"""


class Beta(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        kept = tempfile.TemporaryDirectory()
        cls.addClassCleanup(kept.cleanup)
        cls.key = Path(kept.name) / "key.p8"
        subprocess.run(["openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", cls.key],
                       check=True, capture_output=True)
        source = (REPO / "ops" / "app-store-connect.swift").read_text()
        assert source.count(ASKS_APPLE) == 1, "the tool asks Apple in one place"
        main = Path(kept.name) / "main.swift"
        main.write_text(source.replace(ASKS_APPLE, "try played(request)") + PLAYED)
        cls.tool = Path(kept.name) / "tool"
        subprocess.run(["swiftc", "-module-cache-path", Path(kept.name) / "modules", main, "-o", cls.tool], check=True)

    def beta(self, state, tells_testers=False, reviewing_another=False):
        with tempfile.TemporaryDirectory() as kept:
            play = Path(kept)
            (play / "wrote").touch()
            (play / "answers").write_text(json.dumps({
                "apps": [{"id": "app", "attributes": {"bundleId": "dev.ducktape.app"}}],
                "builds": [{"id": "build", "attributes": {"version": "7", "processingState": "VALID"}}],
                "in review": [{"id": "another", "attributes": {"version": "6"}}] if reviewing_another else [],
                "builds/build/preReleaseVersion": {"id": "version"},
                "builds/build/buildBetaDetail": {
                    "id": "detail", "attributes": {"externalBuildState": state, "autoNotifyEnabled": tells_testers}},
            }))
            ran = subprocess.run([self.tool, "beta", "dev.ducktape.app", "7", EXTERNAL], capture_output=True, text=True,
                                 env={**os.environ, "PLAY": kept, "DUCKTAPE_NOTARY_KEY": str(self.key),
                                      "DUCKTAPE_NOTARY_KEY_ID": "id", "DUCKTAPE_NOTARY_ISSUER": "issuer"})
            wrote = [json.loads(line) for line in (play / "wrote").read_text().splitlines()]
        return ran, [act for act in wrote
                     if act[1].startswith(("buildBeta", "betaAppReview")) or act[1].endswith("/relationships/builds")]

    def holds(self, ran, said, wrote, *acts):
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(json.loads(ran.stdout), {"build": "7", **said})
        self.assertEqual([f"{method} {path}" for method, path, _ in wrote], list(acts))

    GIVEN = "POST betaGroups/made/relationships/builds"
    TURNED_ON = "PATCH buildBetaDetails/detail"
    SENT = "POST betaAppReviewSubmissions"
    RELEASED = "POST buildBetaNotifications"

    def test_a_new_build_is_sent_to_review_and_reaches_testers_once_approved(self):
        ran, wrote = self.beta("READY_FOR_BETA_SUBMISSION")
        self.holds(ran, {"outcome": "submitted"}, wrote, self.GIVEN, self.TURNED_ON, self.SENT)
        self.assertEqual(wrote[1][2]["attributes"], {"autoNotifyEnabled": True})
        self.assertEqual(wrote[2][2]["relationships"]["build"]["data"]["id"], "build")

    def test_a_new_build_waits_while_apple_reviews_another(self):
        ran, wrote = self.beta("READY_FOR_BETA_SUBMISSION", reviewing_another=True)
        self.holds(ran, {"outcome": "waits", "in_review": "6"}, wrote)

    def test_a_build_in_review_reaches_testers_once_approved(self):
        for state in ("WAITING_FOR_BETA_REVIEW", "IN_BETA_REVIEW"):
            with self.subTest(state):
                ran, wrote = self.beta(state)
                self.holds(ran, {"outcome": "stands", "state": state}, wrote, self.GIVEN, self.TURNED_ON)

    def test_a_build_approved_but_held_is_released_whatever_else_apple_reviews(self):
        for state in ("BETA_APPROVED", "READY_FOR_BETA_TESTING"):
            with self.subTest(state):
                ran, wrote = self.beta(state, reviewing_another=True)
                self.holds(ran, {"outcome": "released"}, wrote, self.GIVEN, self.RELEASED)
                self.assertEqual(wrote[1][2]["relationships"]["build"]["data"]["id"], "build")

    def test_a_build_apple_releases_itself_or_testers_have_is_told_of_once(self):
        for state, tells_testers in (("BETA_APPROVED", True), ("IN_BETA_TESTING", False)):
            with self.subTest(state):
                ran, wrote = self.beta(state, tells_testers)
                self.holds(ran, {"outcome": "stands", "state": state}, wrote, self.GIVEN)

    def test_a_build_apple_rejected_fails(self):
        ran, wrote = self.beta("BETA_REJECTED")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("BETA_REJECTED", ran.stderr)
        self.assertEqual([f"{method} {path}" for method, path, _ in wrote], [self.GIVEN])


if __name__ == "__main__":
    unittest.main()
