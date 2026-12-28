#!/usr/bin/env python3
# Tests for the signer's tools (developer-id.sh, release-manifest.sh, r2-mirror.sh, ducktape-mirror.sh, testflight.sh, announce.sh, over r2.sh): each runs in a copy of its repo over stubs of security, the signing scripts, cargo, curl, aws and xcodebuild, which log what they saw; and for the release workflows' jobs, read from their files.
# Run it with `python3 ops/signer/signer-tools-test.py`; it needs only python3, tar and bash 5 or later first on PATH, which each tool runs under by its path as the signer runs it.
import base64
import hashlib
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
DUCKTAPE_PLATFORMS = ["linux-x86_64", "linux-aarch64", "macos-aarch64"]
COMMANDS = [f"ducktape-sealed-{platform}{suffix}" for platform in DUCKTAPE_PLATFORMS for suffix in ("", ".sha256")]
IDENTITY = "0A1B2C3D4E5F60718293A4B5C6D7E8F901234567"
MAC_BUILD = "85fc0ef8-483a-31e9-a229-e654e80147c7"
COMMIT = "c0ffee" * 6 + "c0ff"
NOTARY_KEY = "-----BEGIN PRIVATE KEY-----\nnotary-secret\n-----END PRIVATE KEY-----\n"
SECRETS = {
    "notary-key": base64.b64encode(NOTARY_KEY.encode()).decode(),
    "notary-key-id": "KEYID12345",
    "notary-issuer": "issuer-0000",
    "release-signing-key": "07" * 32,
    "r2-access-key-id": "r2-access-secret",
    "r2-secret-access-key": "r2-secret-secret",
    "r2-account-id": "r2account",
    "r2-bucket": "ducktape-bucket",
}
WATCHED = ["RELEASE_SIGNING_KEY", "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "DUCKTAPE_NOTARY_KEY",
           "DUCKTAPE_NOTARY_KEY_ID", "DUCKTAPE_NOTARY_ISSUER", "DUCKTAPE_CODESIGN_IDENTITY",
           "DUCKTAPE_CODESIGN_KEYCHAIN", "DUCKTAPE_PROVISIONING_PROFILE", "DUCKTAPE_ENTITLEMENTS",
           "DUCKTAPE_HELPER_ENTITLEMENTS", "DUCKTAPE_WIDGETS_ENTITLEMENTS"]

LOGGING = f"""#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
def log(tool, **more):
    entry = {{"tool": tool, "argv": sys.argv[1:], "cwd": os.getcwd()}}
    entry["env"] = {{name: os.environ[name] for name in {WATCHED!r} if name in os.environ}}
    entry.update(more)
    with open(os.environ["STUB_LOG"], "a") as file:
        file.write(json.dumps(entry) + "\\n")
"""

STUBS = {
    "security": """
log("security")
args = sys.argv[1:]
if args[0] == "find-identity":
    if os.environ.get("STUB_NO_IDENTITY"):
        print("     0 valid identities found")
    else:
        print('  1) %s "Developer ID Application: Ducktape (TEAM123)"' % os.environ["STUB_IDENTITY"])
        print("     1 valid identities found")
elif args[0] == "find-certificate":
    print("SHA-256 hash: FFFF")
    print("SHA-1 hash: %s" % os.environ["STUB_IDENTITY"].lower())
    print("-----BEGIN CERTIFICATE-----")
    print("Q0VSVA==")
    print("-----END CERTIFICATE-----")
elif args[0] == "find-generic-password":
    secrets = json.loads(os.environ["STUB_SECRETS"])
    service, account = args[args.index("-s") + 1], args[args.index("-a") + 1]
    if service != "dev.ducktape.signer" or account not in secrets:
        sys.exit(44)
    print(secrets[account])
else:
    sys.exit(2)
""",
    "openssl": """
log("openssl", stdin=sys.stdin.read())
print("serial=0A1B2C")
""",
    "plutil": """
log("plutil")
if "ApplicationProperties.CFBundleVersion" in sys.argv:
    print(os.environ["STUB_BUILD"])
else:
    print(Path(sys.argv[-1]).read_text())
""",
    "xcodebuild": """
args = sys.argv[1:]
log("xcodebuild", key=Path(args[args.index("-authenticationKeyPath") + 1]).read_text(),
    options=Path(args[args.index("-exportOptionsPlist") + 1]).read_text(),
    unpacked=(Path(args[args.index("-archivePath") + 1]) / "Info.plist").exists(),
    path_head=os.environ["PATH"].split(":")[0])
""",
    "swift": """
args = sys.argv[1:]
log("swift", notary_key=Path(os.environ["DUCKTAPE_NOTARY_KEY"]).read_text())
if args[1] == "profile":
    Path(args[4]).write_text("profile for " + args[2] + " " + args[3])
""",
    "spctl": """
log("spctl")
""",
    "tar": """
log("tar")
args = [arg for arg in sys.argv[1:] if arg not in ("--no-mac-metadata", "--no-xattrs")]
os.execv(os.environ["STUB_REAL_TAR"], ["tar", *args])
""",
    "cargo": """
log("cargo")
target = Path(os.environ.get("CARGO_TARGET_DIR") or Path.cwd() / "target") / "release"
target.mkdir(parents=True, exist_ok=True)
built = sys.argv[sys.argv.index("--bin") + 1]
shutil_source = Path(os.environ.get("STUB_BIN_" + built.replace("-", "_").upper()) 
                     or os.environ["STUB_PUBLISH_RELEASE" if built == "publish-release" else "STUB_SIGN_NODE_RELEASE"])
(target / built).write_text(shutil_source.read_text())
(target / built).chmod(0o755)
""",
    "curl": """
log("curl")
if "-I" in sys.argv:
    sys.exit(22 if os.environ.get("STUB_NO_ARCHIVES") else 0)
if sys.argv[-1].endswith("release.json"):
    held = os.environ.get("STUB_NODE_RELEASE")
    print(held or "")
    sys.exit(0 if held else 22)
mirrored = os.environ.get("STUB_MIRRORED")
if mirrored is None:
    sys.exit(22)
artifacts = {"macos-aarch64": {"sha256": "ab" * 32, "size": 1}}
print(json.dumps({"manifest": json.dumps({"sequence": int(mirrored), "artifacts": artifacts}), "signature": "00"}))
""",
    "aws": """
args = sys.argv[1:]
sent = Path(args[2]).read_bytes().decode(errors="replace") if args[:2] == ["s3", "cp"] and Path(args[2]).is_file() else None
log("aws", sent=sent)
fails_to = os.environ.get("STUB_AWS_FAILS_TO")
if fails_to and args[:2] == ["s3", "cp"] and args[3].endswith(fails_to):
    sys.exit(1)
if args[:2] == ["s3api", "get-object"]:
    fails = os.environ.get("STUB_BUCKET_FAILS")
    held = os.environ.get("STUB_BUCKET_RELEASE")
    if fails:
        print(fails, file=sys.stderr)
        sys.exit(254)
    if held is None:
        print("An error occurred (NoSuchKey) when calling the GetObject operation: The specified key does not exist.", file=sys.stderr)
        sys.exit(254)
    Path(args[args.index("--key") + 2]).write_text(held)
""",
}

PUBLISH_RELEASE = """
import hashlib
args = sys.argv[1:]
flags = {}
archives, installers = [], []
for flag, value in zip(args[::2], args[1::2]):
    if flag == "--archive":
        archives.append(value.split("=", 1))
    elif flag == "--installer":
        installers.append(value.split("=", 1))
    else:
        flags[flag] = value
log("publish-release", inputs=os.environ.get("SIGNER_INPUTS"))
out = Path(flags["--out"])
out.mkdir(parents=True, exist_ok=True)
channel = flags["--channel"]
files, names, artifacts = [], [], {}
for platform, path in archives:
    data = Path(path).read_bytes()
    sha = hashlib.sha256(data).hexdigest()
    name = f"Release-{platform}-{sha}.tar.gz"
    artifacts[platform] = {"sha256": sha, "size": len(data), "url": f"https://downloads.test/app/{name}"}
    (out / name).write_bytes(data)
    names.append(name)
    files.append({"path": f"{flags['--record'].rstrip('/')}/{sha}/{name}", "from": f"{out.name}/{name}"})
signed_installers = {}
for platform, path in installers:
    data = Path(path).read_bytes()
    sha = hashlib.sha256(data).hexdigest()
    name = f"Release-{platform}-{sha}.{path.rsplit('.', 1)[1]}"
    signed_installers[platform] = {"sha256": sha, "size": len(data), "url": f"https://downloads.test/app/{name}"}
    (out / name).write_bytes(data)
    names.append(name)
manifest = {"schema": 1, "channel": channel, "sequence": int(flags["--sequence"]), "artifacts": artifacts}
if signed_installers:
    manifest["installers"] = signed_installers
(out / f"{channel}.json").write_text(json.dumps({"manifest": json.dumps(manifest), "signature": "00" * 64}))
(out / "record.json").write_text("record of " + flags["--sequence"])
tag = {"name": f"release/{channel}/{flags['--sequence']}", "message": "record", "time": int(flags["--sequence"])}
(out / "publish.json").write_text(json.dumps({"files": files, "tag": tag}))
for name in names + [f"{channel}.json"]:
    print(name)
"""


class Rig:
    def __init__(self, root):
        self.root = root.resolve()
        root = self.root
        self.repo = root / "repo"
        (self.repo / "ops" / "signer").mkdir(parents=True)
        for tool in ("developer-id.sh", "release-manifest.sh", "r2-mirror.sh", "download-page.py", "ducktape-mirror.sh", "testflight.sh",
                     "r2.sh", "announce.sh", "announce.py"):
            shutil.copy(HERE / tool, self.repo / "ops" / "signer" / tool)
        (self.repo / "publisher.env").write_text("# who\nDOWNLOADS=https://downloads.test\nSITE=https://site.test\nAPPLE_TEAM=TEAM123\n")
        sign = self.repo / "ops" / "sign-app-macos.sh"
        sign.write_text(LOGGING + "\nlog('sign-app-macos', profile=Path(os.environ['DUCKTAPE_PROVISIONING_PROFILE']).read_text(), "
                        "widgets_profile=Path(os.environ['DUCKTAPE_WIDGETS_PROFILE']).read_text())\n"
                        "Path(sys.argv[2]).write_text('dmg')\n(Path(sys.argv[1]) / 'Contents' / 'signed').write_text('yes')\n")
        sign.chmod(0o755)
        (self.repo / "ops" / "app-store-connect.swift").write_text("// stub\n")
        self.bin = root / "bin"
        self.bin.mkdir()
        for name, body in STUBS.items():
            path = self.bin / name
            path.write_text(LOGGING + body)
            path.chmod(0o755)
        self.publish_release = root / "publish-release"
        self.publish_release.write_text(LOGGING + PUBLISH_RELEASE)
        self.sign_node_release = root / "sign-node-release"
        self.sign_node_release.write_text(LOGGING + "\nrelease = Path(sys.argv[2]).read_text()\nlog('sign-node-release', sequence=sys.argv[1], signed=release)\n"
                                          "if os.environ.get('STUB_SIGNS_NO_NODE_RELEASE'):\n    sys.exit('sign-node-release: this seed signs no release of that date')\n"
                                          "print(json.dumps({'manifest': release, 'signature': '5a' * 64}))\n")
        self.log = root / "log"
        self.work = root / "work"
        self.inputs = self.work / "inputs"
        self.out = self.work / "out"
        self.out.mkdir(parents=True)

    def env(self, **more):
        env = {
            "PATH": f"{self.bin}:{os.environ['PATH']}",
            "HOME": str(self.root),
            "TMPDIR": str(self.root),
            "STUB_LOG": str(self.log),
            "STUB_IDENTITY": IDENTITY,
            "STUB_SECRETS": json.dumps(SECRETS),
            "STUB_REAL_TAR": shutil.which("tar"),
            "STUB_PUBLISH_RELEASE": str(self.publish_release),
            "STUB_SIGN_NODE_RELEASE": str(self.sign_node_release),
            "STUB_BUILD": "1792500000",
            "SIGNER_REPO": "app",
            "SIGNER_COMMIT": "c0ffee" * 6 + "c0ff",
            "SIGNER_CHECK": "1900",
            "SIGNER_INPUTS": str(self.work / "inputs.json"),
        }
        env.update(more)
        return env

    def run(self, tool, **env):
        return subprocess.run([str(self.repo / "ops" / "signer" / tool), str(self.inputs), str(self.out)],
                              capture_output=True, text=True, env=self.env(**env))

    def entries(self, tool=None):
        if not self.log.exists():
            return []
        entries = [json.loads(line) for line in self.log.read_text().splitlines()]
        return [entry for entry in entries if tool is None or entry["tool"] == tool]

    def unsigned_bundle(self):
        macos = self.inputs / "macos"
        macos.mkdir(parents=True)
        app = self.root / "bundle" / "Ducktape.app" / "Contents"
        widgets = app / "PlugIns" / "Widgets.appex" / "Contents"
        widgets.mkdir(parents=True)
        (app / "Info.plist").write_text("dev.ducktape.app")
        (widgets / "Info.plist").write_text("dev.ducktape.app.Widgets")
        with tarfile.open(macos / "ducktape-app-unsigned.app.tar.gz", "w:gz") as archive:
            archive.add(app.parent, arcname="Ducktape.app")
        (macos / "entitlements.plist").write_text("built commit's entitlements")
        (macos / "helper-entitlements.plist").write_text("built commit's helper entitlements")
        (macos / "widgets-entitlements.plist").write_text("built commit's widgets entitlements")

    def xcarchive(self):
        archive = self.inputs / "archive"
        archive.mkdir(parents=True)
        built = self.root / "phone" / "Ducktape.xcarchive"
        built.mkdir(parents=True)
        (built / "Info.plist").write_text("<plist/>")
        with tarfile.open(archive / "Ducktape.xcarchive.tar.gz", "w:gz") as packed:
            packed.add(built, arcname="Ducktape.xcarchive")

    def plan(self, sequence=1792500000):
        linux = self.inputs / "linux"
        linux.mkdir(parents=True)
        plan = {"commit": "c0ffee" * 6 + "c0ff", "sequence": sequence, "version": "0.1.0",
                "display": "0.1.0+c0ffeec", "published_at": "2026-10-20T07:20:00Z"}
        (linux / "plan.json").write_text(json.dumps(plan))
        return linux

    def release_inputs(self, sequence=1792500000):
        linux = self.plan(sequence)
        (linux / "ducktape-app-x86_64-unknown-linux-gnu.tar.gz").write_bytes(b"linux archive")
        signed = self.inputs / "macos-sign"
        signed.mkdir(parents=True)
        (signed / "ducktape-app-aarch64-apple-darwin.app.tar.gz").write_bytes(b"macos archive")
        (signed / "ducktape-app-aarch64-apple-darwin.dmg").write_bytes(b"macos disk image")
        built = self.inputs / "macos"
        built.mkdir(parents=True)
        (built / f"{MAC_BUILD}.dSYM.tar.gz").write_bytes(b"macos symbols")

    def ducktape_release(self, time=1792500000):
        programs = self.inputs / "programs"
        programs.mkdir(parents=True)
        pack = b"programs pack"
        pack_sha = hashlib.sha256(pack).hexdigest()
        (programs / f"programs-{pack_sha}.tar.zst").write_bytes(pack)
        (programs / "programs.sha256").write_text(pack_sha + "\n")
        (programs / "release.json").write_text(json.dumps({
            "commit": COMMIT, "time": time, "programs": "ab" * 20, "programs_time": time,
            "anchors": "a4" * 20, "anchors_time": time, "codes": "c4" * 20, "codes_time": time,
            "page": "ac" * 20, "page_time": 1792500001,
            "pack": f"programs-{pack_sha}.tar.zst"}))
        web = self.inputs / "web"
        web.mkdir(parents=True)
        page = b"web pack"
        page_sha = hashlib.sha256(page).hexdigest()
        (web / f"web-{page_sha}.tar.zst").write_bytes(page)
        (web / "web.sha256").write_text(page_sha + "\n")
        (web / "app.commit").write_text("ac" * 20 + "\n")
        (web / "app.time").write_text("1792500001\n")
        for platform in DUCKTAPE_PLATFORMS:
            folder = self.inputs / platform
            folder.mkdir(parents=True)
            for kind in ("ducktape", "halo", "ducktape-found", "git-remote-duck", "ducktape-sealed"):
                name = f"{kind}-{platform}"
                binary = f"{platform} {kind}".encode()
                (folder / name).write_bytes(binary)
                (folder / f"{name}.sha256").write_text(f"{hashlib.sha256(binary).hexdigest()}  {name}\n")
        return [f"programs-{pack_sha}.tar.zst", f"web-{page_sha}.tar.zst"]

    def released_source(self):
        files = []
        for name, commit in (("core", COMMIT), ("programs", "ab" * 20), ("app", "ac" * 20)):
            texts = {"objects/pack/pack-1.idx": "index", "objects/pack/pack-1.pack": "pack",
                     "objects/info/packs": "P pack-1.pack\n\n", "HEAD": "ref: refs/heads/main\n",
                     "info/refs": f"{commit}\trefs/heads/main\n"}
            for path, text in texts.items():
                file = self.inputs / "source" / name / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text(text)
                files.append(f"{name}/{path}")
        return files

    def published(self, channel, sequence=1792500000):
        self.release_inputs(sequence)
        ran = self.run("release-manifest.sh", SIGNER_ENV_CHANNEL=channel)
        assert ran.returncode == 0, said(ran)
        shutil.move(self.out, self.inputs / "publish")
        self.out.mkdir()
        self.log.unlink()
        return (self.inputs / "publish" / "upload-order").read_text().split()


def said(ran):
    return ran.stdout + ran.stderr


class ReleaseWorkflows(unittest.TestCase):
    def setUp(self):
        files = sorted((HERE.parents[1] / ".forge" / "workflows").glob("release-*.toml"))
        self.workflows = {file.name: tomllib.loads(file.read_text()) for file in files}

    def test_no_release_job_asks_a_running_network(self):
        for workflow, parsed in self.workflows.items():
            jobs = parsed["jobs"]
            ids = {job["id"] for job in jobs}
            for job in jobs:
                asked = [value for value in job.get("env", {}).values() if "://" in value]
                elsewhere = [url for url in asked if not url.startswith("https://downloads.test/")]
                self.assertEqual(elsewhere, [], f"{workflow}'s {job['id']}: a release serves every network, so only the mirror it publishes to is asked")
                self.assertLessEqual(set(job.get("needs", [])), ids, f"{workflow}'s {job['id']} needs a job that is not there")

    def test_each_landing_is_a_development_release_and_a_dispatch_the_stable_one(self):
        stable = {"dispatch": ["stable"], "trigger": False, "supersede": "waiting"}
        landing = {"push": ["main"], "trigger": False, "supersede": "waiting", "awaited": True}
        self.assertEqual({workflow: parsed["on"] for workflow, parsed in self.workflows.items()},
                         {"release-development.toml": landing, "release-phone.toml": stable, "release-stable.toml": stable},
                         "what landed is on the development channel without anybody sending it, and the phone goes out with the stable desktop")

    def test_a_mirrored_release_is_handed_its_mac_builds_symbols(self):
        mirrors = {workflow: job for workflow, parsed in self.workflows.items() for job in parsed["jobs"] if job["steps"] == ["r2-mirror"]}
        self.assertEqual(sorted(mirrors), ["release-development.toml", "release-stable.toml"])
        for workflow, job in mirrors.items():
            self.assertIn("macos", job["needs"], f"{workflow}: the build's own outputs go with the next release")

    def test_the_phone_waits_on_no_build_of_the_desktops(self):
        phone = self.workflows["release-phone.toml"]
        self.assertEqual([job["id"] for job in phone["jobs"]], ["archive", "testflight"],
                         "a run waits for a started run of its file, so a desktop job in the phone's file is one the next phone build waits for")
        dispatched = [(file, job) for file, parsed in self.workflows.items()
                      if "stable" in parsed["on"].get("dispatch", []) for job in parsed["jobs"]]
        steps = [file for file, job in dispatched if job["steps"] == ["testflight"]]
        self.assertEqual(steps, ["release-phone.toml"], "the phone's upload stands in its own file alone")
        shared = [(file, job["id"]) for file, job in dispatched if "mac-release" in job["runs-on"]]
        self.assertEqual(shared[0], ("release-phone.toml", "archive"),
                         "the Mac release slot takes one build at a time, in the order of the files' names and then of their jobs, so the phone's few minutes go first")


class Modes(unittest.TestCase):
    def test_each_tool_the_signer_runs_is_executable(self):
        for tool in ("developer-id.sh", "release-manifest.sh", "r2-mirror.sh", "ducktape-mirror.sh", "testflight.sh", "announce.sh"):
            self.assertTrue(os.access(HERE / tool, os.X_OK), f"the signer runs {tool} by its path, so it must be executable")


class DeveloperId(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.rig = Rig(Path(self.temp.name))
        self.rig.unsigned_bundle()

    def tearDown(self):
        self.temp.cleanup()

    def test_it_signs_with_the_built_commits_entitlements_and_the_identitys_profile_of_each_bundle(self):
        ran = self.rig.run("developer-id.sh")
        self.assertEqual(ran.returncode, 0, said(ran))
        [sign] = self.rig.entries("sign-app-macos")
        macos = self.rig.inputs / "macos"
        self.assertEqual(sign["env"]["DUCKTAPE_ENTITLEMENTS"], str(macos / "entitlements.plist"))
        self.assertEqual(sign["env"]["DUCKTAPE_HELPER_ENTITLEMENTS"], str(macos / "helper-entitlements.plist"))
        self.assertEqual(sign["env"]["DUCKTAPE_WIDGETS_ENTITLEMENTS"], str(macos / "widgets-entitlements.plist"))
        self.assertEqual(sign["env"]["DUCKTAPE_CODESIGN_IDENTITY"], IDENTITY)
        self.assertEqual(sign["profile"], "profile for dev.ducktape.app 0A1B2C")
        self.assertEqual(sign["widgets_profile"], "profile for dev.ducktape.app.Widgets 0A1B2C")
        self.assertEqual(sign["argv"][1], str(self.rig.out / "ducktape-app-aarch64-apple-darwin.dmg"))
        self.assertEqual(sign["env"]["DUCKTAPE_NOTARY_KEY_ID"], SECRETS["notary-key-id"])
        profiles = self.rig.entries("swift")
        self.assertEqual(len(profiles), 2)
        for swift in profiles:
            self.assertEqual(swift["argv"][:2], [str(self.rig.repo / "ops" / "app-store-connect.swift"), "profile"])
            self.assertEqual(swift["notary_key"], NOTARY_KEY, "the .p8 as it was before base64")
        self.assertFalse(Path(sign["env"]["DUCKTAPE_NOTARY_KEY"]).exists(), "the notary key's file is gone after")
        assessed = [entry["argv"][-1] for entry in self.rig.entries("spctl")]
        self.assertEqual(assessed, [sign["argv"][1], sign["argv"][0]], "the DMG, then the app")
        self.assertEqual(sorted(path.name for path in self.rig.out.iterdir()),
                         ["ducktape-app-aarch64-apple-darwin.app.tar.gz", "ducktape-app-aarch64-apple-darwin.dmg"])
        with tarfile.open(self.rig.out / "ducktape-app-aarch64-apple-darwin.app.tar.gz") as archive:
            self.assertIn("Ducktape.app/Contents/signed", archive.getnames(), "the archive holds the signed bundle")
        for value in [*SECRETS.values(), "notary-secret"]:
            self.assertNotIn(value, said(ran))

    def test_without_an_identity_it_signs_nothing(self):
        ran = self.rig.run("developer-id.sh", STUB_NO_IDENTITY="1")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("no Developer ID Application identity", ran.stderr)
        self.assertEqual(self.rig.entries("sign-app-macos"), [])
        self.assertEqual(list(self.rig.out.iterdir()), [])


class ReleaseManifest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.rig = Rig(Path(self.temp.name))
        self.rig.release_inputs()

    def tearDown(self):
        self.temp.cleanup()

    def test_it_builds_before_any_key_signs_and_records_and_touches_no_mirror(self):
        ran = self.rig.run("release-manifest.sh", SIGNER_ENV_CHANNEL="development")
        self.assertEqual(ran.returncode, 0, said(ran))
        tools = [entry["tool"] for entry in self.rig.entries()]
        self.assertNotIn("aws", tools, "a publish the signer may still refuse never reaches R2")
        self.assertNotIn("curl", tools)
        asked_for = [entry["argv"][entry["argv"].index("-a") + 1] for entry in self.rig.entries("security")]
        self.assertEqual(asked_for, ["release-signing-key"], "no R2 key is read")
        self.assertLess(tools.index("cargo"), tools.index("security"), "publish-release is built before a key is read")
        [cargo] = self.rig.entries("cargo")
        self.assertEqual(cargo["argv"], ["build", "--locked", "--release", "-p", "ducktape-updater", "--bin", "publish-release"])
        self.assertEqual(cargo["cwd"], str(self.rig.repo))
        self.assertEqual(cargo["env"], {})
        [publish] = self.rig.entries("publish-release")
        self.assertEqual(publish["env"], {"RELEASE_SIGNING_KEY": SECRETS["release-signing-key"]})
        argv = publish["argv"]
        flags = dict(zip(argv[::2], argv[1::2]))
        self.assertEqual((flags["--channel"], flags["--sequence"], flags["--display"], flags["--published-at"]),
                         ("development", "1792500000", "0.1.0+c0ffeec", "2026-10-20T07:20:00Z"))
        self.assertEqual(flags["--record"], "/shared/releases/app/")
        archives = [value for flag, value in zip(argv[::2], argv[1::2]) if flag == "--archive"]
        self.assertEqual(archives, [
            f"linux-x86_64={self.rig.inputs}/linux/ducktape-app-x86_64-unknown-linux-gnu.tar.gz",
            f"macos-aarch64={self.rig.inputs}/macos-sign/ducktape-app-aarch64-apple-darwin.app.tar.gz",
        ])
        installers = [value for flag, value in zip(argv[::2], argv[1::2]) if flag == "--installer"]
        self.assertEqual(installers, [f"macos-aarch64={self.rig.inputs}/macos-sign/ducktape-app-aarch64-apple-darwin.dmg"])
        self.assertEqual(sorted(path.name for path in self.rig.out.iterdir()),
                         ["development.json", "publish.json", "record.json", "upload-order"])
        order = (self.rig.out / "upload-order").read_text().split()
        self.assertEqual(order[-1], "development.json")
        self.assertEqual(len(order), 4, "publish-release's printed order, kept for r2-mirror")
        asked = json.loads((self.rig.out / "publish.json").read_text())
        for item in asked["files"]:
            source = (self.rig.work / item["from"]).resolve()
            self.assertTrue(source.is_file(), f"{item['from']} is a file of the check's work")
            self.assertIn(self.rig.work.resolve(), source.parents)
            self.assertNotIn(self.rig.out.resolve(), source.parents, "the archives are not put again as outputs")
        for value in SECRETS.values():
            self.assertNotIn(value, said(ran))

    def test_without_a_channel_it_builds_and_signs_nothing(self):
        ran = self.rig.run("release-manifest.sh")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("CHANNEL", ran.stderr)
        self.assertEqual(self.rig.entries(), [])


class Mirror(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.rig = Rig(Path(self.temp.name))

    def tearDown(self):
        self.temp.cleanup()

    def test_a_channel_file_the_publish_job_did_not_write_mirrors_nothing(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="development")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("the publish job wrote no development.json", ran.stderr)
        self.assertEqual(self.rig.entries("aws"), [])

    def test_it_uploads_by_publish_releases_names_archives_first_then_the_channel_file(self):
        order = self.rig.published("development")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="development")
        self.assertEqual(ran.returncode, 0, said(ran))
        uploads = self.rig.entries("aws")
        self.assertEqual(len(uploads), 6, "the symbols, the release and the page")
        symbols, *uploads = uploads
        self.assertEqual(symbols["argv"][3], f"s3://ducktape-bucket/app/symbols/{MAC_BUILD}.dSYM.tar.gz", "found by the UUID a crash report gives")
        self.assertEqual(Path(symbols["argv"][2]).read_bytes(), b"macos symbols")
        release = [uploads[0], uploads[1], uploads[2], uploads[4]]
        names = [Path(entry["argv"][2]).name for entry in release]
        self.assertEqual(names, order, "the names and order publish-release printed, the channel file last of all")
        for entry, platform, kind in zip(uploads, ["linux", "macos-sign", "macos-sign"], ["*.tar.gz", "*.tar.gz", "*.dmg"]):
            handed = next((self.rig.inputs / platform).glob(kind)).read_bytes()
            self.assertEqual(Path(entry["argv"][2]).read_bytes(), handed)
        sent = Path(uploads[4]["argv"][2]).read_text()
        self.assertEqual(sent, (self.rig.inputs / "publish" / "development.json").read_text(), "the signed channel file, byte for byte")
        page = uploads[3]["argv"]
        self.assertEqual(page[3], "s3://ducktape-bucket/app/index.html")
        self.assertEqual(page[page.index("--content-type") + 1], "text/html; charset=utf-8")
        text = Path(page[2]).read_text()
        manifest = json.loads(json.loads(sent)["manifest"])
        self.assertIn(f'href="{manifest["artifacts"]["macos-aarch64"]["url"]}"', text, "the url the signed channel file names")
        self.assertIn(f'href="{manifest["installers"]["macos-aarch64"]["url"]}"', text, "the signed DMG, beside the archive")
        self.assertIn("Mac (Apple silicon) · .dmg", text)
        self.assertIn("Mac (Apple silicon) · .tar.gz", text)
        self.assertIn("Linux (x86_64)<", text, "a platform with no installer keeps its one row")
        self.assertNotIn('id="app-stable"', text, "a channel the mirror does not answer is left out")
        self.assertIn('<h2 id="app">The app</h2>', text)
        self.assertNotIn('<h2 id="node">', text, "no node release answers, so no node heading")
        self.assertRegex(text, r'<meta property="og:image" content="https://[^"{]+/cards/duck\.jpg">', "a pasted link to the page shows the publisher's picture")
        for entry in release:
            argv = entry["argv"]
            cache = argv[argv.index("--cache-control") + 1]
            immutable = "public, max-age=31536000, immutable"
            self.assertEqual(cache, immutable if argv[2].endswith((".tar.gz", ".dmg")) else "public, max-age=60")
            self.assertEqual(argv[3], f"s3://ducktape-bucket/app/{Path(argv[2]).name}")
            self.assertEqual(argv[argv.index("--endpoint-url") + 1], "https://r2account.r2.cloudflarestorage.com")
            self.assertEqual(entry["env"], {"AWS_ACCESS_KEY_ID": SECRETS["r2-access-key-id"],
                                            "AWS_SECRET_ACCESS_KEY": SECRETS["r2-secret-access-key"]})
        for value in SECRETS.values():
            self.assertNotIn(value, said(ran))

    def test_it_mirrors_nothing_over_the_same_or_a_newer_published_sequence(self):
        self.rig.published("stable")
        for mirrored in ("1792500000", "1792500001"):
            ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED=mirrored)
            self.assertEqual(ran.returncode, 0, said(ran))
            self.assertIn("not mirrored", ran.stdout)
            self.assertEqual(self.rig.entries("aws"), [])
            self.assertEqual(self.rig.entries("security"), [], "no R2 key is read for a skipped mirror")

    def test_it_mirrors_over_an_older_published_sequence(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999")
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual(len(self.rig.entries("aws")), 6)

    def test_stable_lists_both_channels_by_their_signed_urls(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999")
        self.assertEqual(ran.returncode, 0, said(ran))
        uploads = self.rig.entries("aws")
        self.assertEqual(uploads[-1]["argv"][3], "s3://ducktape-bucket/app/stable.json", "the channel file last of all")
        text = Path(uploads[-2]["argv"][2]).read_text()
        manifest = json.loads(json.loads((self.rig.inputs / "publish" / "stable.json").read_text())["manifest"])
        for platform in ("macos-aarch64", "linux-x86_64"):
            self.assertIn(f'href="{manifest["artifacts"][platform]["url"]}"', text)
        self.assertIn(manifest["artifacts"]["macos-aarch64"]["sha256"], text)
        self.assertIn('id="app-development"', text, "the other channel, as the mirror holds it")
        self.assertIn(f'href="https://downloads.test/app/Ducktape-{"ab" * 32}-macos-aarch64.tar.gz"', text,
                      "a channel file published before urls, linked by the mirror's name")

    def test_the_page_leaves_out_a_channel_whose_archives_do_not_answer(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999", STUB_NO_ARCHIVES="1")
        self.assertEqual(ran.returncode, 0, said(ran))
        text = Path(self.rig.entries("aws")[-2]["argv"][2]).read_text()
        self.assertIn('id="app-stable"', text)
        self.assertNotIn('id="app-development"', text, "no button that would answer 404")

    def test_the_page_lists_the_node_release_by_the_urls_its_release_json_names(self):
        self.rig.published("stable")
        url = "https://downloads.test/ducktape/ducktape-linux-x86_64"
        node = {"commit": "dde292a4" * 5, "time": 1792400000, "binaries": {"linux-x86_64": {"url": url, "sha256": "cd" * 32, "size": 9}}}
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999", STUB_NODE_RELEASE=json.dumps(node))
        self.assertEqual(ran.returncode, 0, said(ran))
        text = Path(self.rig.entries("aws")[-2]["argv"][2]).read_text()
        self.assertIn('<section id="node-release"><h3>Release <span class="version">dde292a</span>', text)
        self.assertIn("19 Oct 2026, 08:53 UTC", text, "release.json's time, as a reader reads it")
        self.assertIn(f'href="{url}"', text)
        self.assertIn("cd" * 32, text)

    def test_a_node_release_json_naming_no_binaries_is_linked_by_the_mirrors_names(self):
        self.rig.published("stable")
        node = {"commit": "dde292a4" * 5, "time": 1792400000}
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999", STUB_NODE_RELEASE=json.dumps(node))
        self.assertEqual(ran.returncode, 0, said(ran))
        text = Path(self.rig.entries("aws")[-2]["argv"][2]).read_text()
        for platform in DUCKTAPE_PLATFORMS:
            self.assertIn(f'href="https://downloads.test/ducktape/ducktape-{platform}"', text)

    def test_a_release_whose_build_kept_no_symbols_mirrors_nothing(self):
        self.rig.published("stable")
        (self.rig.inputs / "macos" / f"{MAC_BUILD}.dSYM.tar.gz").unlink()
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("kept no symbols", ran.stderr)
        self.assertEqual(self.rig.entries(), [], "refused before any key is read")

    def test_a_failed_upload_leaves_the_channel_file_unsent_so_a_rerun_mirrors_it_all(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999", STUB_AWS_FAILS_TO="index.html")
        self.assertNotEqual(ran.returncode, 0)
        sent = [entry["argv"][3] for entry in self.rig.entries("aws")]
        self.assertFalse(any(dest.endswith("stable.json") for dest in sent), "the mirror still publishes the older release, so it is mirrored again")

    def test_a_channel_file_naming_other_archives_mirrors_nothing(self):
        self.rig.published("stable")
        (self.rig.inputs / "linux" / "ducktape-app-x86_64-unknown-linux-gnu.tar.gz").write_bytes(b"another linux archive")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("linux-x86_64 archive is not the one handed over", ran.stderr)
        self.assertEqual(self.rig.entries("aws"), [])
        self.assertEqual(self.rig.entries("security"), [])

    def test_a_dmg_that_is_not_the_signed_one_mirrors_nothing(self):
        self.rig.published("stable")
        (self.rig.inputs / "macos-sign" / "ducktape-app-aarch64-apple-darwin.dmg").write_bytes(b"another disk image")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("macos-aarch64 installer is not the one handed over", ran.stderr)
        self.assertEqual(self.rig.entries("aws"), [])
        self.assertEqual(self.rig.entries("security"), [])

    def test_without_a_channel_it_mirrors_nothing(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("CHANNEL", ran.stderr)
        self.assertEqual(self.rig.entries(), [])


class DucktapeMirror(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.rig = Rig(Path(self.temp.name))

    def tearDown(self):
        self.temp.cleanup()

    def uploads(self):
        return [entry for entry in self.rig.entries("aws") if entry["argv"][:2] == ["s3", "cp"]]

    def advanced(self, held, **sources):
        record = self.rig.inputs / "programs/release.json"
        handed = {key: value for key, value in {**json.loads(record.read_text()), **sources}.items() if value is not None}
        record.write_text(json.dumps(handed))
        if "page" in handed:
            (self.rig.inputs / "web/app.commit").write_text(handed["page"] + "\n")
            (self.rig.inputs / "web/app.time").write_text(f"{handed['page_time']}\n")
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        sent = [Path(entry["argv"][2]) for entry in self.uploads()]
        self.rig.log.unlink()
        return [path.name for path in sent], json.loads(sent[-1].read_text())

    def test_it_uploads_the_pack_first_each_binary_with_its_sum_then_the_release_signed_and_plain(self):
        packs = self.rig.ducktape_release()
        ran = self.rig.run("ducktape-mirror.sh")
        self.assertEqual(ran.returncode, 0, said(ran))
        uploads = self.uploads()
        names = [Path(entry["argv"][2]).name for entry in uploads]
        binaries = [name for platform in DUCKTAPE_PLATFORMS for kind in ("ducktape", "halo", "ducktape-found", "git-remote-duck")
                    for name in (f"{kind}-{platform}", f"{kind}-{platform}.sha256")]
        self.assertEqual(names, [*packs, *COMMANDS, *binaries, "index.html", "release.signed.json", "release.json"])
        for entry in uploads:
            argv = entry["argv"]
            name = Path(argv[2]).name
            cache = argv[argv.index("--cache-control") + 1]
            immutable = "public, max-age=31536000, immutable"
            self.assertEqual(cache, immutable if name.endswith(".tar.zst") else "public, max-age=60")
            self.assertEqual(argv[3], "s3://ducktape-bucket/app/index.html" if name == "index.html" else f"s3://ducktape-bucket/ducktape/{name}")
            self.assertEqual(entry["env"], {"AWS_ACCESS_KEY_ID": SECRETS["r2-access-key-id"],
                                            "AWS_SECRET_ACCESS_KEY": SECRETS["r2-secret-access-key"]})
        release = json.loads(Path(uploads[-1]["argv"][2]).read_text())
        release["sealed"] = release["commands"]["ducktape-sealed"]
        for platform in DUCKTAPE_PLATFORMS:
            for kind, key in (("ducktape", "binaries"), ("halo", "halo"), ("ducktape-found", "found"), ("git-remote-duck", "git"),
                              ("ducktape-sealed", "sealed")):
                body = (self.rig.inputs / platform / f"{kind}-{platform}").read_bytes()
                named = {"url": f"https://downloads.test/ducktape/{kind}-{platform}",
                         "sha256": hashlib.sha256(body).hexdigest(), "size": len(body)}
                if kind in ("ducktape", "halo"):
                    named["blob"] = hashlib.sha256(f"core {len(body)}".encode() + b"\0" + body).hexdigest()
                self.assertEqual(release[key][platform], named)
        signed = json.loads(uploads[-2]["sent"])
        self.assertEqual(signed["manifest"], uploads[-1]["sent"], "the signature is over release.json's text as sent")
        [signing] = self.rig.entries("sign-node-release")
        self.assertEqual(signing["sequence"], "1792500001", "by the key that signs at the newest date the release names")
        self.assertEqual(signing["env"], {"RELEASE_SIGNING_KEY": SECRETS["release-signing-key"]})
        tools = [entry["tool"] for entry in self.rig.entries()]
        self.assertLess(tools.index("cargo"), tools.index("security"), "it builds before any key is read")
        page = Path(uploads[-3]["argv"][2]).read_text()
        self.assertIn('<section id="node-release"><h3>Release <span class="version">', page)
        self.assertIn(f'href="{release["binaries"]["linux-aarch64"]["url"]}"', page)
        for value in SECRETS.values():
            self.assertNotIn(value, said(ran))

    def built(self, platform, executes=7, **inputs):
        named = {"DUCKTAPE_PUBLISHED": "https://downloads.test/ducktape/stable", **inputs}
        (self.rig.inputs / platform / "source.json").write_text(json.dumps({"executes": executes, "inputs": named}))
        return named

    def test_the_release_names_the_one_source_its_platforms_were_built_from(self):
        self.rig.ducktape_release()
        for platform in DUCKTAPE_PLATFORMS:
            named = self.built(platform, **({"DUCKTAPE_APPLE_TOOLS": "sdk 27.2"} if platform.startswith("macos") else {}))
        repository = "duck://net/forge/core"
        ran = self.rig.run("ducktape-mirror.sh", SIGNER_ENV_SOURCE=repository, STUB_BUCKET_RELEASE=json.dumps({"time": 1792499999, "source": "older"}))
        self.assertEqual(ran.returncode, 0, said(ran))
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual(release["source"], {"repository": repository, "inputs": named, "executes": 7})

    def test_a_core_that_says_no_source_keeps_none_of_the_core_before(self):
        self.rig.ducktape_release()
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps({"time": 1792499999, "source": "older"}))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertNotIn("source", json.loads(Path(self.uploads()[-1]["argv"][2]).read_text()))

    def test_a_part_no_release_has_any_more_leaves_the_record_at_the_next(self):
        self.rig.ducktape_release()
        held = {"time": 1792499999, "lab": "older", "lab_time": 1792400000}
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual([key for key in release if key.startswith("lab")], [])

    def test_a_source_that_is_not_one_and_whole_is_refused(self):
        self.rig.ducktape_release()
        repository = "duck://net/forge/core"
        first, *rest = DUCKTAPE_PLATFORMS

        def refused(words, source=repository):
            ran = self.rig.run("ducktape-mirror.sh", SIGNER_ENV_SOURCE=source)
            self.assertNotEqual(ran.returncode, 0)
            self.assertIn(words, ran.stderr)
            self.assertEqual(self.rig.entries("aws"), [])

        refused("come together")
        self.built(first)
        refused("come together")
        for platform in rest:
            self.built(platform)
        refused("come together", source="")
        self.built(rest[-1], DUCKTAPE_PUBLISHED="https://elsewhere")
        refused("other DUCKTAPE_PUBLISHED")
        self.built(rest[-1], executes=8)
        refused("other rules")

    def test_the_releases_source_goes_up_before_it_each_copys_refs_after_the_packs_they_need(self):
        packs = self.rig.ducktape_release()
        source = self.rig.released_source()
        ran = self.rig.run("ducktape-mirror.sh")
        self.assertEqual(ran.returncode, 0, said(ran))
        uploads = [entry["argv"] for entry in self.uploads()]
        self.assertEqual([argv[3] for argv in uploads][:len(source) + 1],
                         [*(f"s3://ducktape-bucket/source/{path}" for path in source), f"s3://ducktape-bucket/ducktape/{packs[0]}"])
        for argv in uploads[:len(source)]:
            kept = "public, max-age=31536000, immutable" if "/objects/pack/" in argv[3] else "no-cache"
            self.assertEqual(argv[argv.index("--cache-control") + 1], kept, argv[3])

    def test_source_at_another_commit_than_the_releases_mirrors_nothing(self):
        self.rig.ducktape_release()
        self.rig.released_source()
        (self.rig.inputs / "source/programs/info/refs").write_text("ad" * 20 + "\trefs/heads/main\n")
        ran = self.rig.run("ducktape-mirror.sh")
        self.assertEqual(ran.returncode, 1, said(ran))
        self.assertIn("the source handed over is not programs's at", said(ran))
        self.assertEqual(self.uploads(), [])

    def test_a_release_the_key_does_not_sign_leaves_the_bucket_as_it_was(self):
        self.rig.ducktape_release()
        ran = self.rig.run("ducktape-mirror.sh", STUB_SIGNS_NO_NODE_RELEASE="1")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("signs no release of that date", ran.stderr)
        self.assertEqual(self.uploads(), [], "no binary goes up under the name an older release.json still gives")

    def test_a_build_that_handed_nothing_over_mirrors_nothing(self):
        self.rig.ducktape_release()
        away = self.rig.root / "away"
        for job in ("programs", "web", *DUCKTAPE_PLATFORMS):
            with self.subTest(job):
                handed = self.rig.inputs / job
                handed.rename(away)
                ran = self.rig.run("ducktape-mirror.sh")
                away.rename(handed)
                self.assertNotEqual(ran.returncode, 0)
                self.assertIn(f"inputs/{job}/", ran.stderr)
                self.assertEqual(self.rig.entries(), [], "no key is read and nothing goes up")

    def test_it_mirrors_nothing_over_a_release_as_new_in_the_bucket(self):
        self.rig.ducktape_release()
        held = json.loads((self.rig.inputs / "programs/release.json").read_text())
        held.update(app="ac" * 20, app_time=1792500001)
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertIn("not mirrored", ran.stdout)
        self.assertEqual(self.uploads(), [])

    def test_a_new_app_replaces_the_pack_that_carries_its_page_and_every_platform(self):
        pack, web = self.rig.ducktape_release()
        held = json.loads((self.rig.inputs / "programs/release.json").read_text())
        held.update(app="aa" * 20, app_time=1792500000, page="aa" * 20, page_time=1792500000, pack="programs-older.tar.zst")
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        names = [Path(entry["argv"][2]).name for entry in self.uploads()]
        self.assertEqual(names, [pack, web, *COMMANDS] + [f"{kind}-{platform}{suffix}" for platform in DUCKTAPE_PLATFORMS
                                              for kind in ("ducktape", "halo", "ducktape-found", "git-remote-duck")
                                              for suffix in ("", ".sha256")] + ["index.html", "release.signed.json", "release.json"])
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual((release["commit"], release["time"], release["pack"]), (COMMIT, 1792500000, pack))
        self.assertEqual((release["app"], release["app_time"]), ("ac" * 20, 1792500001))
        self.assertEqual((release["page"], release["page_time"]), ("ac" * 20, 1792500001))

    def test_first_complete_build_supplies_missing_app_and_page_at_same_core(self):
        packs = self.rig.ducktape_release()
        held = json.loads((self.rig.inputs / "programs/release.json").read_text())
        del held["page"], held["page_time"]
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual([Path(entry["argv"][2]).name for entry in self.uploads()[:2]], packs)
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual((release["app"], release["page"]), ("ac" * 20, "ac" * 20))

    def test_stable_does_not_advance_a_pack_or_core_with_an_older_app(self):
        self.rig.ducktape_release()
        held = {"commit": "ca" * 20, "time": 1792499999, "app": "ea" * 20, "app_time": 1792500002,
                "programs": "cb" * 20, "programs_time": 1792499999}
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("rolling back", ran.stderr)
        self.assertEqual(self.uploads(), [])

    def test_stable_does_not_advance_binaries_over_a_newer_pack(self):
        self.rig.ducktape_release()
        held = {"commit": COMMIT, "time": 1792500000, "app": "aa" * 20, "app_time": 1792500000,
                "programs": "cb" * 20, "programs_time": 1792500002}
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertNotEqual(ran.returncode, 0)
        self.assertEqual(self.uploads(), [])

    def test_different_apps_at_the_same_date_are_not_ordered(self):
        self.rig.ducktape_release()
        held = json.loads((self.rig.inputs / "programs/release.json").read_text())
        held.update(app="aa" * 20, app_time=1792500001)
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("different app commits", ran.stderr)
        self.assertEqual(self.uploads(), [])

    def test_it_mirrors_over_an_older_release_in_the_bucket(self):
        self.rig.ducktape_release()
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps({"time": 1792499999}))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual(len(self.uploads()), 35)

    def test_a_pack_recommending_other_networks_replaces_the_one_made_from_the_same_programs(self):
        pack, web = self.rig.ducktape_release()
        handed = json.loads((self.rig.inputs / "programs/release.json").read_text())
        held = {**handed, "app": "ac" * 20, "app_time": 1792500001, "pack": "programs-older.tar.zst",
                "anchors": "a3" * 20, "anchors_time": 1792499999, "binaries": {}, "halo": {}}
        handed.update(anchors_time=1792586400)
        (self.rig.inputs / "programs/release.json").write_text(json.dumps(handed))
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual([Path(entry["argv"][2]).name for entry in self.uploads()], [pack, web, *COMMANDS, "index.html", "release.signed.json", "release.json"])
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual(release.pop("commands").keys(), {"ducktape-sealed"})
        self.assertEqual(release, {**held, "pack": pack, "anchors": "a4" * 20, "anchors_time": 1792586400})
        [signing] = self.rig.entries("sign-node-release")
        self.assertEqual(signing["sequence"], "1792586400", "by the key that signs at the newest date the release names")
        self.assertIn("21 Oct 2026, 12:40 UTC", Path(self.uploads()[-3]["argv"][2]).read_text())

    def test_a_pack_of_newer_codes_alone_replaces_the_one_before_it_and_one_of_older_codes_goes_nowhere(self):
        pack, web = self.rig.ducktape_release()
        record = self.rig.inputs / "programs/release.json"
        held = {**json.loads(record.read_text()), "app": "ac" * 20, "app_time": 1792500001, "pack": "programs-older.tar.zst"}
        record.write_text(json.dumps({**json.loads(record.read_text()), "codes": "c5" * 20, "codes_time": 1792586400}))
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual([Path(entry["argv"][2]).name for entry in self.uploads()], [pack, web, *COMMANDS, "index.html", "release.signed.json", "release.json"])
        held = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual((held["pack"], held["codes"], held["codes_time"]), (pack, "c5" * 20, 1792586400))
        [signing] = self.rig.entries("sign-node-release")
        self.assertEqual(signing["sequence"], "1792586400")
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps({**held, "codes": "c6" * 20, "codes_time": 1792586401}))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertIn("not mirrored", ran.stdout)

    def test_a_release_whose_record_names_no_codes_is_taken_and_takes_the_first_pack_that_does(self):
        pack, _ = self.rig.ducktape_release()
        held = {**json.loads((self.rig.inputs / "programs/release.json").read_text()),
                "app": "ac" * 20, "app_time": 1792500001, "pack": "programs-older.tar.zst"}
        del held["codes"], held["codes_time"]
        names, held = self.advanced(held, codes=None, codes_time=None, programs="b2" * 20, programs_time=1792500200)
        self.assertEqual((names[0], held["programs"]), (pack, "b2" * 20))
        self.assertNotIn("codes", held)
        _, held = self.advanced({**held, "pack": "programs-older.tar.zst"}, codes="c4" * 20, codes_time=1792500000)
        self.assertEqual((held["pack"], held["codes"]), (pack, "c4" * 20))

    def test_a_release_that_names_no_anchors_takes_the_first_pack_that_does(self):
        pack, web = self.rig.ducktape_release()
        held = json.loads((self.rig.inputs / "programs/release.json").read_text())
        held.update(app="ac" * 20, app_time=1792500001, pack="programs-older.tar.zst")
        del held["anchors"], held["anchors_time"]
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual([Path(entry["argv"][2]).name for entry in self.uploads()], [pack, web, *COMMANDS, "index.html", "release.signed.json", "release.json"])
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual((release["pack"], release["anchors"]), (pack, "a4" * 20))

    def test_a_release_whose_record_names_no_page_is_mirrored_whole(self):
        packs = self.rig.ducktape_release()
        record = self.rig.inputs / "programs/release.json"
        handed = json.loads(record.read_text())
        del handed["page"], handed["page_time"]
        record.write_text(json.dumps(handed))
        held = {"commit": "c0" * 20, "time": 1792499990, "app": "a0" * 20, "app_time": 1792499990,
                "programs": "b0" * 20, "programs_time": 1792499990, "anchors": "a3" * 20, "anchors_time": 1792499990,
                "pack": "programs-older.tar.zst"}
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        names = [Path(entry["argv"][2]).name for entry in self.uploads()]
        self.assertEqual(names[:8], [packs[0], *COMMANDS, packs[1]], "the web archive goes up with the binaries")
        self.assertEqual(len(names), 35)
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual((release["pack"], release["commit"], release["app"]), (packs[0], COMMIT, "ac" * 20))
        self.assertNotIn("page", release)
        self.assertNotIn("page_time", release)

    def test_without_a_page_the_web_archive_goes_with_the_binaries_built_to_fetch_it(self):
        pack, web = self.rig.ducktape_release()
        held = {**json.loads((self.rig.inputs / "programs/release.json").read_text()),
                "app": "ac" * 20, "app_time": 1792500001, "pack": "programs-held.tar.zst"}
        del held["page"], held["page_time"]
        names, held = self.advanced(held, page=None, page_time=None, commit="c2" * 20, time=1792500100)
        self.assertEqual(names[:2], [web, "ducktape-linux-x86_64"])
        self.assertNotIn(pack, names)
        self.assertNotIn("ducktape-sealed-linux-x86_64", names, "it is built of programs, which did not advance")
        self.assertEqual((held["commit"], held["pack"]), ("c2" * 20, "programs-held.tar.zst"))
        names, held = self.advanced(held, programs="b2" * 20, programs_time=1792500200)
        self.assertEqual(names, [pack, *COMMANDS, "index.html", "release.signed.json", "release.json"])
        self.assertEqual((held["programs"], held["pack"]), ("b2" * 20, pack))

    def test_a_pack_without_a_page_leaves_no_page_named_when_it_replaces_one_that_had_it(self):
        pack, web = self.rig.ducktape_release()
        held = {**json.loads((self.rig.inputs / "programs/release.json").read_text()),
                "app": "ac" * 20, "app_time": 1792500001, "pack": "programs-held.tar.zst"}
        names, held = self.advanced(held, page=None, page_time=None, commit="c2" * 20, time=1792500100)
        self.assertEqual((names[0], held["page"], held["pack"]), (web, "ac" * 20, "programs-held.tar.zst"))
        names, held = self.advanced(held, programs="b2" * 20, programs_time=1792500200)
        self.assertEqual((names, held["pack"]), ([pack, *COMMANDS, "index.html", "release.signed.json", "release.json"], pack))
        self.assertNotIn("page", held)
        self.assertNotIn("page_time", held)

    def test_a_channel_other_than_stable_mirrors_nothing(self):
        self.rig.ducktape_release()
        for channel in ("development", "beta"):
            with self.subTest(channel):
                ran = self.rig.run("ducktape-mirror.sh", SIGNER_ENV_CHANNEL=channel)
                self.assertNotEqual(ran.returncode, 0)
                self.assertIn(f"no node release is published on channel {channel}", ran.stderr)
                self.assertEqual(self.rig.entries("aws"), [])

    def test_a_bucket_that_does_not_answer_mirrors_nothing(self):
        self.rig.ducktape_release()
        failed = "An error occurred (InternalError) when calling the GetObject operation (reached max retries: 2): 500"
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_FAILS=failed)
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("did not read, so nothing is mirrored", ran.stderr)
        self.assertEqual(self.uploads(), [])
        for value in SECRETS.values():
            self.assertNotIn(value, said(ran))

    def test_a_held_release_with_no_time_mirrors_nothing(self):
        self.rig.ducktape_release()
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps({"commit": "c0ffee"}))
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("names no time", ran.stderr)
        self.assertEqual(self.uploads(), [])

    def test_a_binary_its_sum_does_not_name_mirrors_nothing(self):
        self.rig.ducktape_release()
        (self.rig.inputs / "linux-aarch64" / "ducktape-linux-aarch64").write_bytes(b"another node")
        ran = self.rig.run("ducktape-mirror.sh")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("ducktape-linux-aarch64.sha256 does not name", ran.stderr)
        self.assertEqual(self.rig.entries("aws"), [])
        self.assertEqual(self.rig.entries("security"), [])


class TestFlight(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.rig = Rig(Path(self.temp.name))
        self.rig.xcarchive()
        self.rig.plan()

    def tearDown(self):
        self.temp.cleanup()

    def test_a_job_handed_no_archive_uploads_nothing(self):
        shutil.rmtree(self.rig.inputs / "archive")
        ran = self.rig.run("testflight.sh")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("handed no archive", ran.stderr)
        self.assertEqual(self.rig.entries("security"), [])
        self.assertEqual(self.rig.entries("xcodebuild"), [])

    def test_it_uploads_the_archive_with_the_app_store_connect_key_and_asks_for_its_builds_tag(self):
        ran = self.rig.run("testflight.sh")
        self.assertEqual(ran.returncode, 0, said(ran))
        [export] = self.rig.entries("xcodebuild")
        argv = export["argv"]
        self.assertEqual(argv[0], "-exportArchive")
        self.assertTrue(export["unpacked"], "the archive is unpacked before the export")
        self.assertEqual(export["path_head"], "/usr/bin", "the export pairs /usr/bin/rsync with the system rsync")
        self.assertIn("-allowProvisioningUpdates", argv)
        self.assertEqual(argv[argv.index("-authenticationKeyID") + 1], SECRETS["notary-key-id"])
        self.assertEqual(argv[argv.index("-authenticationKeyIssuerID") + 1], SECRETS["notary-issuer"])
        self.assertEqual(export["key"], NOTARY_KEY, "the .p8 as it was before base64")
        self.assertIn("<key>destination</key><string>upload</string>", export["options"])
        self.assertFalse(Path(argv[argv.index("-authenticationKeyPath") + 1]).exists(), "the key's file is gone after")
        publish = json.loads((self.rig.out / "publish.json").read_text())
        commit = "c0ffee" * 6 + "c0ff"
        self.assertEqual(publish, {"tag": {"name": "testflight/1792500000",
                                           "message": f"TestFlight build 1792500000 of {commit}", "time": 1792500000}})
        self.assertEqual(self.rig.entries("aws"), [])

    def test_an_upload_gives_the_build_to_no_outside_tester(self):
        ran = self.rig.run("testflight.sh")
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual(len(self.rig.entries("xcodebuild")), 1)
        self.assertEqual(self.rig.entries("swift"), [], "nothing writes to App Store Connect after the upload")
        read = [entry["argv"][entry["argv"].index("-a") + 1] for entry in self.rig.entries("security")]
        self.assertEqual(set(read), {"notary-key", "notary-key-id", "notary-issuer"})

    def test_an_archive_without_a_whole_build_number_is_not_uploaded(self):
        ran = self.rig.run("testflight.sh", STUB_BUILD="1.0")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("not a whole number", ran.stderr)
        self.assertEqual(self.rig.entries("security"), [])
        self.assertEqual(self.rig.entries("xcodebuild"), [])

    def test_without_an_archive_no_key_is_read(self):
        (self.rig.inputs / "archive" / "Ducktape.xcarchive.tar.gz").unlink()
        ran = self.rig.run("testflight.sh")
        self.assertNotEqual(ran.returncode, 0)
        self.assertEqual(self.rig.entries("security"), [])
        self.assertEqual(self.rig.entries("xcodebuild"), [])
        self.assertFalse((self.rig.out / "publish.json").exists())


def channel_file(sequence):
    artifacts = {"macos-aarch64": {"sha256": "ab" * 32, "size": 1, "url": f"https://downloads.test/app/Release-{sequence}.tar.gz"}}
    release = {"display": "0.1.0+c0ffeec"}
    return json.dumps({"manifest": json.dumps({"sequence": sequence, "release": release, "artifacts": artifacts}), "signature": "00"})


NOTES = {
    "previous": {"sequence": 1792400000, "commit": "be" * 20},
    "notes": [{"change": "940", "note": "A long press on a message opens its menu."}, {"change": "938", "note": "Pictures cost less memory."}],
    "quiet": ["939"],
}


class Announce(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.rig = Rig(Path(self.temp.name))
        (self.rig.inputs / "notes").mkdir(parents=True)
        (self.rig.inputs / "publish").mkdir(parents=True)
        (self.rig.inputs / "publish" / "stable.json").write_text(channel_file(1792500000))

    def tearDown(self):
        self.temp.cleanup()

    def noted(self, notes):
        (self.rig.inputs / "notes" / "notes.json").write_text(json.dumps(notes))

    def test_it_asks_for_one_post_of_the_notes_and_its_details_in_that_posts_thread(self):
        self.noted(NOTES)
        ran = self.rig.run("announce.sh", SIGNER_ENV_CHANNEL="stable", SIGNER_ENV_ROOM="release")
        self.assertEqual(ran.returncode, 0, said(ran))
        root, details = json.loads((self.rig.out / "publish.json").read_text())["posts"]
        self.assertEqual((root["id"], root["room"]), ("release-stable-1792500000", "release"))
        self.assertEqual(root["text"].splitlines(), [
            "**Desktop stable and TestFlight 0.1.0+c0ffeec: what's new**",
            "• A long press on a message opens its menu.",
            "• Pictures cost less memory.",
        ])
        self.assertEqual((details["id"], details["under"]), ("release-stable-1792500000-details", "release-stable-1792500000"))
        self.assertIn("• Changes: 940, 938", details["text"])
        self.assertIn("• Left out, release note none: 939", details["text"])
        self.assertIn(f"`{'be' * 20}`", details["text"])
        self.assertEqual(self.rig.entries(), [], "it reads no key and touches no mirror")

    def test_a_release_whose_changes_all_say_none_asks_for_nothing(self):
        self.noted({**NOTES, "notes": []})
        ran = self.rig.run("announce.sh", SIGNER_ENV_CHANNEL="stable", SIGNER_ENV_ROOM="release")
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertFalse((self.rig.out / "publish.json").exists())

    def test_it_names_the_release_the_signed_channel_file_names(self):
        self.noted(NOTES)
        (self.rig.inputs / "publish" / "stable.json").write_text(channel_file(1792600000))
        ran = self.rig.run("announce.sh", SIGNER_ENV_CHANNEL="stable", SIGNER_ENV_ROOM="release")
        self.assertEqual(ran.returncode, 0, said(ran))
        root, details = json.loads((self.rig.out / "publish.json").read_text())["posts"]
        self.assertEqual(root["id"], "release-stable-1792600000")
        self.assertIn("• Release: release/stable/1792600000", details["text"])

    def test_without_notes_or_a_room_it_announces_nothing(self):
        ran = self.rig.run("announce.sh", SIGNER_ENV_CHANNEL="stable", SIGNER_ENV_ROOM="release")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("wrote no notes.json", ran.stderr)
        self.noted(NOTES)
        ran = self.rig.run("announce.sh", SIGNER_ENV_CHANNEL="stable")
        self.assertNotEqual(ran.returncode, 0)
        self.assertFalse((self.rig.out / "publish.json").exists())


if __name__ == "__main__":
    unittest.main()
