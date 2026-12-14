#!/usr/bin/env python3
# Tests for the signer's tools (developer-id.sh, release-manifest.sh, r2-mirror.sh, ducktape-mirror.sh, testflight.sh, switch.sh, all over r2.sh): each runs in a copy of its repo over stubs of security, the signing scripts, cargo, curl, aws and xcodebuild, which log what they saw.
# Run it with `python3 ops/signer/signer-tools-test.py`; it needs only python3, tar and bash 5 or later first on PATH, which each tool runs under by its path as the signer runs it.
import base64
import hashlib
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
DUCKTAPE_PLATFORMS = ["linux-x86_64", "linux-aarch64", "macos-aarch64"]
IDENTITY = "0A1B2C3D4E5F60718293A4B5C6D7E8F901234567"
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
           "DUCKTAPE_HELPER_ENTITLEMENTS"]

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
print(os.environ["STUB_BUILD"] if "ApplicationProperties.CFBundleVersion" in sys.argv else "dev.ducktape.app")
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
Path(args[3]).write_text("profile for " + args[1] + " " + args[2])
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
                     or os.environ["STUB_PUBLISH_RELEASE" if built == "publish-release" else "STUB_SIGN_RECORD"])
(target / built).write_text(shutil_source.read_text())
(target / built).chmod(0o755)
""",
    "curl": """
log("curl")
if "-I" in sys.argv:
    sys.exit(22 if os.environ.get("STUB_NO_ARCHIVES") else 0)
for suffix, answer in json.loads(os.environ.get("STUB_ANSWERS", "{}")).items():
    if sys.argv[-1].endswith(suffix):
        sys.stdout.buffer.write(Path(answer["file"]).read_bytes() if isinstance(answer, dict) else answer.encode())
        sys.exit(0)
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
    artifacts[platform] = {"sha256": sha, "size": len(data), "url": f"https://dl.ducktape.industries/app/{name}"}
    (out / name).write_bytes(data)
    names.append(name)
    files.append({"path": f"{flags['--record'].rstrip('/')}/{sha}/{name}", "from": f"{out.name}/{name}"})
signed_installers = {}
for platform, path in installers:
    data = Path(path).read_bytes()
    sha = hashlib.sha256(data).hexdigest()
    name = f"Release-{platform}-{sha}.{path.rsplit('.', 1)[1]}"
    signed_installers[platform] = {"sha256": sha, "size": len(data), "url": f"https://dl.ducktape.industries/app/{name}"}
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
                     "release-record.sh", "r2.sh", "switch.sh"):
            shutil.copy(HERE / tool, self.repo / "ops" / "signer" / tool)
        sign = self.repo / "ops" / "sign-app-macos.sh"
        sign.write_text(LOGGING + "\nlog('sign-app-macos', profile=Path(os.environ['DUCKTAPE_PROVISIONING_PROFILE']).read_text())\n"
                        "Path(sys.argv[2]).write_text('dmg')\n(Path(sys.argv[1]) / 'Contents' / 'signed').write_text('yes')\n")
        sign.chmod(0o755)
        (self.repo / "ops" / "apple-profile.swift").write_text("// stub\n")
        self.bin = root / "bin"
        self.bin.mkdir()
        for name, body in STUBS.items():
            path = self.bin / name
            path.write_text(LOGGING + body)
            path.chmod(0o755)
        self.publish_release = root / "publish-release"
        self.publish_release.write_text(LOGGING + PUBLISH_RELEASE)
        self.sign_record = root / "sign-record"
        self.sign_record.write_text(LOGGING + "\nlog('sign-record', signed=Path(sys.argv[1]).read_text())\nprint('5a' * 64)\n")
        self.log = root / "log"
        self.work = root / "work"
        self.inputs = self.work / "inputs"
        self.out = self.work / "out"
        self.out.mkdir(parents=True)
        self.verdict("live 11 (https://node.example speaks contract 11)")

    def verdict(self, line):
        (self.inputs / "contract").mkdir(parents=True, exist_ok=True)
        (self.inputs / "contract" / "contract.txt").write_text(line + "\n")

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
            "STUB_SIGN_RECORD": str(self.sign_record),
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
        app.mkdir(parents=True)
        (app / "Info.plist").write_text("<plist/>")
        with tarfile.open(macos / "ducktape-app-unsigned.app.tar.gz", "w:gz") as archive:
            archive.add(app.parent, arcname="Ducktape.app")
        (macos / "entitlements.plist").write_text("built commit's entitlements")
        (macos / "helper-entitlements.plist").write_text("built commit's helper entitlements")

    def xcarchive(self):
        archive = self.inputs / "archive"
        archive.mkdir(parents=True)
        built = self.root / "phone" / "Ducktape.xcarchive"
        built.mkdir(parents=True)
        (built / "Info.plist").write_text("<plist/>")
        with tarfile.open(archive / "Ducktape.xcarchive.tar.gz", "w:gz") as packed:
            packed.add(built, arcname="Ducktape.xcarchive")

    def release_inputs(self, sequence=1792500000):
        linux = self.inputs / "linux"
        linux.mkdir(parents=True)
        plan = {"commit": "c0ffee" * 6 + "c0ff", "sequence": sequence, "version": "0.1.0",
                "display": "0.1.0+c0ffeec", "published_at": "2026-10-20T07:20:00Z"}
        (linux / "plan.json").write_text(json.dumps(plan))
        (linux / "ducktape-app-x86_64-unknown-linux-gnu.tar.gz").write_bytes(b"linux archive")
        signed = self.inputs / "macos-sign"
        signed.mkdir(parents=True)
        (signed / "ducktape-app-aarch64-apple-darwin.app.tar.gz").write_bytes(b"macos archive")
        (signed / "ducktape-app-aarch64-apple-darwin.dmg").write_bytes(b"macos disk image")

    def ducktape_release(self, time=1792500000):
        programs = self.inputs / "programs"
        programs.mkdir(parents=True)
        pack = b"programs pack"
        pack_sha = hashlib.sha256(pack).hexdigest()
        (programs / f"programs-{pack_sha}.tar.zst").write_bytes(pack)
        (programs / "programs.sha256").write_text(pack_sha + "\n")
        (programs / "release.json").write_text(json.dumps({
            "commit": COMMIT, "time": time, "programs": "ab" * 20, "programs_time": time,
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
            for kind in ("ducktape", "halo", "ducktape-found"):
                name = f"{kind}-{platform}"
                binary = f"{platform} {kind}".encode()
                (folder / name).write_bytes(binary)
                (folder / f"{name}.sha256").write_text(f"{hashlib.sha256(binary).hexdigest()}  {name}\n")
        return [f"programs-{pack_sha}.tar.zst", f"web-{page_sha}.tar.zst"]

    def ducktape_pack(self, programs_time):
        programs = self.inputs / "programs"
        programs.mkdir(parents=True)
        pack = b"newer programs pack"
        pack_sha = hashlib.sha256(pack).hexdigest()
        (programs / f"programs-{pack_sha}.tar.zst").write_bytes(pack)
        (programs / "programs.sha256").write_text(pack_sha + "\n")
        name = f"programs-{pack_sha}.tar.zst"
        (programs / "release.json").write_text(json.dumps({"programs": "beef", "pack": name, "programs_time": programs_time}))
        return name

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


class Modes(unittest.TestCase):
    def test_each_tool_the_signer_runs_is_executable(self):
        for tool in ("developer-id.sh", "release-manifest.sh", "r2-mirror.sh", "ducktape-mirror.sh", "testflight.sh", "switch.sh"):
            self.assertTrue(os.access(HERE / tool, os.X_OK), f"the signer runs {tool} by its path, so it must be executable")


class DeveloperId(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.rig = Rig(Path(self.temp.name))
        self.rig.unsigned_bundle()

    def tearDown(self):
        self.temp.cleanup()

    def test_it_signs_with_the_built_commits_entitlements_and_the_identitys_profile(self):
        ran = self.rig.run("developer-id.sh")
        self.assertEqual(ran.returncode, 0, said(ran))
        [sign] = self.rig.entries("sign-app-macos")
        macos = self.rig.inputs / "macos"
        self.assertEqual(sign["env"]["DUCKTAPE_ENTITLEMENTS"], str(macos / "entitlements.plist"))
        self.assertEqual(sign["env"]["DUCKTAPE_HELPER_ENTITLEMENTS"], str(macos / "helper-entitlements.plist"))
        self.assertEqual(sign["env"]["DUCKTAPE_CODESIGN_IDENTITY"], IDENTITY)
        self.assertEqual(sign["profile"], "profile for dev.ducktape.app 0A1B2C")
        self.assertEqual(sign["argv"][1], str(self.rig.out / "ducktape-app-aarch64-apple-darwin.dmg"))
        self.assertEqual(sign["env"]["DUCKTAPE_NOTARY_KEY_ID"], SECRETS["notary-key-id"])
        [swift] = self.rig.entries("swift")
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

    def test_a_phone_archive_it_is_handed_is_signed_as_the_ios_installer(self):
        self.rig.xcarchive()
        ran = self.rig.run("release-manifest.sh", SIGNER_ENV_CHANNEL="stable")
        self.assertEqual(ran.returncode, 0, said(ran))
        [publish] = self.rig.entries("publish-release")
        argv = publish["argv"]
        installers = [value for flag, value in zip(argv[::2], argv[1::2]) if flag == "--installer"]
        self.assertEqual(installers, [f"macos-aarch64={self.rig.inputs}/macos-sign/ducktape-app-aarch64-apple-darwin.dmg",
                                      f"ios-aarch64={self.rig.inputs}/archive/Ducktape.xcarchive.tar.gz"])
        signed = json.loads(json.loads((self.rig.out / "stable.json").read_text())["manifest"])
        self.assertEqual(sorted(signed["installers"]), ["ios-aarch64", "macos-aarch64"])
        self.assertEqual(len((self.rig.out / "upload-order").read_text().split()), 5)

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

    def test_a_phone_archive_is_mirrored_by_its_signed_name_and_kept_for_good(self):
        self.rig.xcarchive()
        order = self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable")
        self.assertEqual(ran.returncode, 0, said(ran))
        sent = [entry["argv"] for entry in self.rig.entries("aws") if entry["argv"][:2] == ["s3", "cp"]]
        [phone] = [argv for argv in sent if "ios-aarch64" in argv[3]]
        self.assertIn(Path(phone[2]).name, order)
        self.assertEqual(Path(phone[2]).read_bytes(), (self.rig.inputs / "archive" / "Ducktape.xcarchive.tar.gz").read_bytes())
        self.assertEqual(phone[phone.index("--cache-control") + 1], "public, max-age=31536000, immutable")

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
        self.assertEqual(len(uploads), 7, "the release, the page, then the record's signature and the record")
        release = [uploads[0], uploads[1], uploads[2], uploads[4]]
        names = [Path(entry["argv"][2]).name for entry in release]
        self.assertEqual(names, order, "the names and order publish-release printed, the channel file last of all")
        for entry, platform, kind in zip(uploads, ["linux", "macos-sign", "macos-sign"], ["*.tar.gz", "*.tar.gz", "*.dmg"]):
            handed = next((self.rig.inputs / platform).glob(kind)).read_bytes()
            self.assertEqual(Path(entry["argv"][2]).read_bytes(), handed)
        sent = Path(uploads[4]["argv"][2]).read_text()
        self.assertEqual(sent, (self.rig.inputs / "publish" / "development.json").read_text(), "the signed channel file, byte for byte")
        self.assertEqual([entry["argv"][3] for entry in uploads[5:]],
                         ["s3://ducktape-bucket/contract/11/desktop-development.json.sig", "s3://ducktape-bucket/contract/11/desktop-development.json"])
        self.assertEqual(json.loads(uploads[6]["sent"]), {"client": "desktop-development", "contract": 11, "commit": COMMIT,
                                                         "channel_file": "https://dl.ducktape.industries/app/development.json",
                                                         "sequence": 1792500000})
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

    def test_over_the_same_sequence_it_writes_only_the_record(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792500000")
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual([entry["argv"][3] for entry in self.rig.entries("aws")],
                         ["s3://ducktape-bucket/contract/11/desktop-stable.json.sig", "s3://ducktape-bucket/contract/11/desktop-stable.json"],
                         "the release is out already, so a rerun records it")

    def test_it_mirrors_nothing_over_a_newer_published_sequence(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792500001")
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertIn("not mirrored", ran.stdout)
        self.assertEqual(self.rig.entries("aws"), [])
        self.assertEqual(self.rig.entries("security"), [], "no R2 key is read for a skipped mirror")

    def test_it_mirrors_over_an_older_published_sequence(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999")
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual(len(self.rig.entries("aws")), 7)

    def test_stable_lists_both_channels_by_their_signed_urls(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999")
        self.assertEqual(ran.returncode, 0, said(ran))
        uploads = self.rig.entries("aws")
        self.assertEqual(uploads[4]["argv"][3], "s3://ducktape-bucket/app/stable.json", "the channel file last of all")
        text = Path(uploads[3]["argv"][2]).read_text()
        manifest = json.loads(json.loads((self.rig.inputs / "publish" / "stable.json").read_text())["manifest"])
        for platform in ("macos-aarch64", "linux-x86_64"):
            self.assertIn(f'href="{manifest["artifacts"][platform]["url"]}"', text)
        self.assertIn(manifest["artifacts"]["macos-aarch64"]["sha256"], text)
        self.assertIn('id="app-development"', text, "the other channel, as the mirror holds it")
        self.assertIn(f'href="https://dl.ducktape.industries/app/Ducktape-{"ab" * 32}-macos-aarch64.tar.gz"', text,
                      "a channel file published before urls, linked by the mirror's name")

    def test_the_page_leaves_out_a_channel_whose_archives_do_not_answer(self):
        self.rig.published("stable")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999", STUB_NO_ARCHIVES="1")
        self.assertEqual(ran.returncode, 0, said(ran))
        text = Path(self.rig.entries("aws")[3]["argv"][2]).read_text()
        self.assertIn('id="app-stable"', text)
        self.assertNotIn('id="app-development"', text, "no button that would answer 404")

    def test_the_page_lists_the_node_release_by_the_urls_its_release_json_names(self):
        self.rig.published("stable")
        url = "https://dl.ducktape.industries/ducktape/ducktape-linux-x86_64"
        node = {"commit": "dde292a4" * 5, "time": 1792400000, "binaries": {"linux-x86_64": {"url": url, "sha256": "cd" * 32, "size": 9}}}
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999", STUB_NODE_RELEASE=json.dumps(node))
        self.assertEqual(ran.returncode, 0, said(ran))
        text = Path(self.rig.entries("aws")[3]["argv"][2]).read_text()
        self.assertIn('<section id="node-release"><h3>Release <span class="version">dde292a</span>', text)
        self.assertIn('<section id="node-development"><h3>Development <span class="version">dde292a</span>', text)
        self.assertIn("19 Oct 2026, 08:53 UTC", text, "release.json's time, as a reader reads it")
        self.assertIn(f'href="{url}"', text)
        self.assertIn("cd" * 32, text)

    def test_a_node_release_json_naming_no_binaries_is_linked_by_the_mirrors_names(self):
        self.rig.published("stable")
        node = {"commit": "dde292a4" * 5, "time": 1792400000}
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable", STUB_MIRRORED="1792499999", STUB_NODE_RELEASE=json.dumps(node))
        self.assertEqual(ran.returncode, 0, said(ran))
        text = Path(self.rig.entries("aws")[3]["argv"][2]).read_text()
        for platform in DUCKTAPE_PLATFORMS:
            self.assertIn(f'href="https://dl.ducktape.industries/ducktape/ducktape-{platform}"', text)
            self.assertIn(f'href="https://dl.ducktape.industries/ducktape/development/ducktape-{platform}"', text)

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

    def test_held_it_mirrors_the_channel_file_under_its_contract_then_the_record_and_no_page(self):
        order = self.rig.published("stable")
        self.rig.verdict("held 12 (https://node.example speaks contract 11)")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable")
        self.assertEqual(ran.returncode, 0, said(ran))
        uploads = self.rig.entries("aws")
        self.assertEqual([entry["argv"][3] for entry in uploads],
                         [f"s3://ducktape-bucket/app/{order[0]}", f"s3://ducktape-bucket/app/{order[1]}", f"s3://ducktape-bucket/app/{order[2]}",
                          "s3://ducktape-bucket/app/contract/12/stable.json", "s3://ducktape-bucket/contract/12/desktop-stable.json.sig",
                          "s3://ducktape-bucket/contract/12/desktop-stable.json"],
                         "the archives where the signed urls name them, the channel file under its contract, the record's signature, the record last, and no page")
        self.assertEqual(uploads[3]["sent"], (self.rig.inputs / "publish" / "stable.json").read_text())
        [signing] = self.rig.entries("sign-record")
        self.assertEqual(signing["signed"], uploads[5]["sent"], "the signature is over the record's bytes as sent")
        self.assertEqual(signing["env"], {"RELEASE_SIGNING_KEY": SECRETS["release-signing-key"]})
        self.assertEqual(uploads[4]["sent"], "5a" * 64 + "\n")
        self.assertEqual(json.loads(uploads[5]["sent"]), {"client": "desktop-stable", "contract": 12, "commit": COMMIT,
                                                         "channel_file": "https://dl.ducktape.industries/app/contract/12/stable.json",
                                                         "sequence": 1792500000})
        self.assertEqual([entry["argv"][-1] for entry in self.rig.entries("curl")],
                         ["https://dl.ducktape.industries/app/contract/12/stable.json"], "the sequence is read where it is held")

    def test_a_verdict_that_is_neither_live_nor_held_mirrors_nothing(self):
        self.rig.published("stable")
        self.rig.verdict("refused")
        ran = self.rig.run("r2-mirror.sh", SIGNER_ENV_CHANNEL="stable")
        self.assertNotEqual(ran.returncode, 0)
        self.assertEqual(self.rig.entries(), [])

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

    def test_it_uploads_the_pack_first_each_binary_with_its_sum_then_release_json(self):
        packs = self.rig.ducktape_release()
        ran = self.rig.run("ducktape-mirror.sh")
        self.assertEqual(ran.returncode, 0, said(ran))
        uploads = self.uploads()
        names = [Path(entry["argv"][2]).name for entry in uploads]
        binaries = [name for platform in DUCKTAPE_PLATFORMS for kind in ("ducktape", "halo", "ducktape-found")
                    for name in (f"{kind}-{platform}", f"{kind}-{platform}.sha256")]
        self.assertEqual(names, [*packs, *binaries, "index.html", "release.json"])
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
        for platform in DUCKTAPE_PLATFORMS:
            for kind, key in (("ducktape", "binaries"), ("halo", "halo"), ("ducktape-found", "found")):
                binary = self.rig.inputs / platform / f"{kind}-{platform}"
                self.assertEqual(release[key][platform], {"url": f"https://dl.ducktape.industries/ducktape/{kind}-{platform}",
                                                          "sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
                                                          "size": binary.stat().st_size})
        page = Path(uploads[-2]["argv"][2]).read_text()
        self.assertIn('<section id="node-release"><h3>Release <span class="version">', page)
        self.assertIn(f'href="{release["binaries"]["linux-aarch64"]["url"]}"', page)
        for value in SECRETS.values():
            self.assertNotIn(value, said(ran))

    def test_it_mirrors_nothing_over_a_release_as_new_in_the_bucket(self):
        self.rig.ducktape_release()
        held = json.loads((self.rig.inputs / "programs/release.json").read_text())
        held.update(app="ac" * 20, app_time=1792500001)
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertIn("not mirrored", ran.stdout)
        self.assertEqual(self.uploads(), [])

    def test_same_core_and_pack_new_app_replaces_web_and_every_platform(self):
        pack, web = self.rig.ducktape_release()
        held = json.loads((self.rig.inputs / "programs/release.json").read_text())
        held.update(app="aa" * 20, app_time=1792500000)
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        names = [Path(entry["argv"][2]).name for entry in self.uploads()]
        self.assertEqual(names, [web] + [f"{kind}-{platform}{suffix}" for platform in DUCKTAPE_PLATFORMS
                                        for kind in ("ducktape", "halo", "ducktape-found")
                                        for suffix in ("", ".sha256")] + ["index.html", "release.json"])
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual((release["commit"], release["time"], release["pack"]), (COMMIT, 1792500000, pack))
        self.assertEqual((release["app"], release["app_time"]), ("ac" * 20, 1792500001))

    def test_first_complete_build_supplies_missing_app_at_same_core(self):
        _, web = self.rig.ducktape_release()
        held = json.loads((self.rig.inputs / "programs/release.json").read_text())
        ran = self.rig.run("ducktape-mirror.sh", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual(Path(self.uploads()[0]["argv"][2]).name, web)
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual(release["app"], "ac" * 20)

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
        self.assertEqual(len(self.uploads()), 22)

    def test_development_goes_under_ducktape_development(self):
        self.rig.ducktape_release()
        ran = self.rig.run("ducktape-mirror.sh", SIGNER_ENV_CHANNEL="development")
        self.assertEqual(ran.returncode, 0, said(ran))
        for entry in self.uploads():
            name = Path(entry["argv"][2]).name
            self.assertEqual(entry["argv"][3], "s3://ducktape-bucket/app/index.html" if name == "index.html" else f"s3://ducktape-bucket/ducktape/development/{name}")
        self.assertIn('<section id="node-development"><h3>Development <span class="version">', Path(self.uploads()[-2]["argv"][2]).read_text())

    def test_a_pack_alone_keeps_the_binaries_the_bucket_holds(self):
        pack = self.rig.ducktape_pack(programs_time=1792500100)
        held = {"commit": "c0ffee", "time": 1792500000, "programs_time": 1792500000, "pack": "programs-older.tar.zst",
                "app": "ac" * 20, "app_time": 1792500001,
                "binaries": {"linux-x86_64": {"url": "https://dl.ducktape.industries/ducktape/development/ducktape-linux-x86_64", "sha256": "ab", "size": 1}},
                "halo": {}}
        ran = self.rig.run("ducktape-mirror.sh", SIGNER_ENV_CHANNEL="development", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual([Path(entry["argv"][2]).name for entry in self.uploads()], [pack, "index.html", "release.json"])
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual(release, {**held, "programs": "beef", "pack": pack, "programs_time": 1792500100})

    def test_binaries_over_a_newer_pack_leave_that_pack(self):
        packs = self.rig.ducktape_release(time=1792500100)
        held = {"commit": "c0ffee", "time": 1792500000, "programs_time": 1792500200, "pack": "programs-newer.tar.zst"}
        ran = self.rig.run("ducktape-mirror.sh", SIGNER_ENV_CHANNEL="development", STUB_BUCKET_RELEASE=json.dumps(held))
        self.assertEqual(ran.returncode, 0, said(ran))
        names = [Path(entry["argv"][2]).name for entry in self.uploads()]
        self.assertNotIn(packs[0], names)
        self.assertEqual(names[0], packs[1])
        release = json.loads(Path(self.uploads()[-1]["argv"][2]).read_text())
        self.assertEqual((release["pack"], release["programs_time"], release["time"]), ("programs-newer.tar.zst", 1792500200, 1792500100))

    def test_an_unknown_channel_mirrors_nothing(self):
        self.rig.ducktape_release()
        ran = self.rig.run("ducktape-mirror.sh", SIGNER_ENV_CHANNEL="beta")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("no node release is published on channel beta", ran.stderr)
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

    def tearDown(self):
        self.temp.cleanup()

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
        uploads = self.rig.entries("aws")
        self.assertEqual([entry["argv"][3] for entry in uploads],
                         ["s3://ducktape-bucket/contract/11/phone.json.sig", "s3://ducktape-bucket/contract/11/phone.json"])
        self.assertEqual(json.loads(uploads[1]["sent"]), {"client": "phone", "contract": 11, "commit": commit, "build": 1792500000})

    def test_held_it_puts_the_archive_in_the_mirror_with_its_record_and_uploads_nothing(self):
        self.rig.verdict("held 12 (https://node.example speaks contract 11)")
        ran = self.rig.run("testflight.sh")
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertEqual(self.rig.entries("xcodebuild"), [])
        self.assertFalse(any("notary-key" in entry["argv"] for entry in self.rig.entries("security")), "no App Store Connect key is read")
        uploads = self.rig.entries("aws")
        self.assertEqual([entry["argv"][3] for entry in uploads],
                         ["s3://ducktape-bucket/contract/12/phone/Ducktape.xcarchive.tar.gz", "s3://ducktape-bucket/contract/12/phone.json.sig",
                          "s3://ducktape-bucket/contract/12/phone.json"])
        packed = (self.rig.inputs / "archive" / "Ducktape.xcarchive.tar.gz").read_bytes()
        self.assertEqual(json.loads(uploads[2]["sent"]), {
            "client": "phone", "contract": 12, "commit": COMMIT, "build": 1792500000,
            "files": {"Ducktape.xcarchive.tar.gz": {"url": "https://dl.ducktape.industries/contract/12/phone/Ducktape.xcarchive.tar.gz",
                                                  "sha256": hashlib.sha256(packed).hexdigest(), "size": len(packed)}}})
        publish = json.loads((self.rig.out / "publish.json").read_text())
        self.assertEqual(publish["tag"]["message"], f"TestFlight build 1792500000 of {COMMIT}, held for contract 12")
        for value in SECRETS.values():
            self.assertNotIn(value, said(ran))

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


GIT_TAGS = """
log("git")
args = sys.argv[1:]
if "-C" in args:
    args = args[args.index("-C") + 2:]
tags = json.loads(os.environ.get("STUB_TAGS", "{}"))
if args[0] == "init":
    Path(args[-1]).mkdir(parents=True, exist_ok=True)
elif args[0] == "fetch":
    if args[-1].split(":")[0] not in tags:
        sys.exit(f"fatal: no {args[-1]}")
elif args[0] == "for-each-ref":
    print(tags[args[-1]])
"""

RECORD_INSTALLER = """
args = sys.argv[1:]
log("record-installer", record=Path(args[args.index("--record-file") + 1]).read_text())
print(os.environ["STUB_INSTALLER"])
"""


class TestFlightFromStable(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.rig = Rig(Path(self.temp.name))
        self.rig.xcarchive()
        handed = self.rig.inputs / "archive"
        self.packed = self.rig.root / "Ducktape.xcarchive.tar.gz"
        (handed / "Ducktape.xcarchive.tar.gz").rename(self.packed)
        handed.rmdir()
        (self.rig.inputs / "contract" / "sequence").write_text("1792500000\n")
        git = self.rig.bin / "git"
        git.write_text(LOGGING + GIT_TAGS)
        git.chmod(0o755)
        self.record_installer = self.rig.root / "record-installer"
        self.record_installer.write_text(LOGGING + RECORD_INSTALLER)
        mine = {"record": 1, "source": {"repo": "app", "commit": COMMIT, "check": 1}}
        self.records = {"refs/tags/release/stable/1792500000": json.dumps(mine)}

    def tearDown(self):
        self.temp.cleanup()

    def upload(self, sha=None, **env):
        sha = sha or hashlib.sha256(self.packed.read_bytes()).hexdigest()
        name = f"Ducktape-{sha}-ios-aarch64.gz"
        stable = {"SIGNER_ENV_FROM": "stable", "STUB_TAGS": json.dumps(self.records),
                  "STUB_BIN_RECORD_INSTALLER": str(self.record_installer),
                  "STUB_INSTALLER": f"https://dl.ducktape.industries/app/{name} {sha}",
                  "STUB_ANSWERS": json.dumps({f"/app/{name}": {"file": str(self.packed)}})}
        return self.rig.run("testflight.sh", **{**stable, **env})

    def test_it_uploads_the_archive_stables_record_of_the_commit_signs(self):
        ran = self.upload()
        self.assertEqual(ran.returncode, 0, said(ran))
        [installer] = self.rig.entries("record-installer")
        self.assertEqual(json.loads(installer["record"])["source"]["commit"], COMMIT, "stable's record of this commit")
        named = dict(zip(installer["argv"][::2], installer["argv"][1::2]))
        self.assertEqual((named["--from"], named["--commit"], named["--platform"]), ("stable", COMMIT, "ios-aarch64"))
        tools = [entry["tool"] for entry in self.rig.entries()]
        self.assertLess(tools.index("record-installer"), tools.index("security"), "the archive is verified before a key is read")
        [export] = self.rig.entries("xcodebuild")
        self.assertTrue(export["unpacked"], "the fetched archive is unpacked before the export")

    def test_bytes_that_are_not_the_signed_archive_are_not_uploaded(self):
        ran = self.upload(sha="00" * 32)
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("is not the archive the stable record signs", ran.stderr)
        self.assertEqual(self.rig.entries("security"), [])
        self.assertEqual(self.rig.entries("xcodebuild"), [])

    def test_a_job_that_names_no_channel_uploads_nothing(self):
        ran = self.upload(SIGNER_ENV_FROM="")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("names the channel whose archive it uploads", ran.stderr)
        self.assertEqual(self.rig.entries("record-installer"), [])
        self.assertEqual(self.rig.entries("security"), [])
        self.assertEqual(self.rig.entries("xcodebuild"), [])

    def test_a_commit_stable_has_not_published_is_not_uploaded(self):
        self.records = {}
        ran = self.upload()
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("stable has not published it", ran.stderr)
        self.assertEqual(self.rig.entries("security"), [])
        self.assertEqual(self.rig.entries("xcodebuild"), [])


def channel_file(sequence):
    artifacts = {"macos-aarch64": {"sha256": "ab" * 32, "size": 1, "url": f"https://dl.ducktape.industries/app/Release-{sequence}.tar.gz"}}
    return json.dumps({"manifest": json.dumps({"sequence": sequence, "artifacts": artifacts}), "signature": "00"})


class Switch(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.rig = Rig(Path(self.temp.name))
        self.rig.verdict("live 12 (https://node.example speaks contract 12)")

    def tearDown(self):
        self.temp.cleanup()

    def test_it_offers_the_channel_file_held_for_the_contract_duckpond_answers(self):
        held = channel_file(1792500000)
        answers = {"/app/contract/12/stable.json": held, "/app/stable.json": channel_file(1792400000)}
        ran = self.rig.run("switch.sh", SIGNER_ENV_CHANNEL="stable", STUB_ANSWERS=json.dumps(answers))
        self.assertEqual(ran.returncode, 0, said(ran))
        uploads = self.rig.entries("aws")
        self.assertEqual([entry["argv"][3] for entry in uploads],
                         ["s3://ducktape-bucket/app/index.html", "s3://ducktape-bucket/app/stable.json"], "the page, then the channel file last")
        self.assertEqual(uploads[1]["sent"], held, "the held channel file, byte for byte")
        self.assertIn('href="https://dl.ducktape.industries/app/Release-1792500000.tar.gz"', uploads[0]["sent"])

    def test_it_offers_nothing_over_a_channel_file_as_new(self):
        answers = {"/app/contract/12/development.json": channel_file(1792500000), "/app/development.json": channel_file(1792500000)}
        ran = self.rig.run("switch.sh", SIGNER_ENV_CHANNEL="development", STUB_ANSWERS=json.dumps(answers))
        self.assertEqual(ran.returncode, 0, said(ran))
        self.assertIn("not switched", ran.stdout)
        self.assertEqual(self.rig.entries("aws"), [])
        self.assertEqual(self.rig.entries("security"), [])

    def test_nothing_held_for_the_contract_offers_nothing(self):
        ran = self.rig.run("switch.sh", SIGNER_ENV_CHANNEL="stable")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("no stable release is held for contract 12", ran.stderr)
        self.assertEqual(self.rig.entries("aws"), [])

    def phone_answers(self, sha=None):
        self.rig.xcarchive()
        packed = self.rig.inputs / "archive" / "Ducktape.xcarchive.tar.gz"
        url = "https://dl.ducktape.industries/contract/12/phone/Ducktape.xcarchive.tar.gz"
        files = {"Ducktape.xcarchive.tar.gz": {"url": url, "sha256": sha or hashlib.sha256(packed.read_bytes()).hexdigest(), "size": 1}}
        record = {"client": "phone", "contract": 12, "commit": "built" * 8, "build": 1792500000, "files": files}
        return json.dumps({"/contract/12/phone.json": json.dumps(record), "/contract/12/phone/Ducktape.xcarchive.tar.gz": {"file": str(packed)}})

    def test_the_phone_uploads_the_held_archive_to_testflight_and_asks_for_no_tag(self):
        ran = self.rig.run("switch.sh", SIGNER_ENV_CHANNEL="phone", STUB_ANSWERS=self.phone_answers())
        self.assertEqual(ran.returncode, 0, said(ran))
        [export] = self.rig.entries("xcodebuild")
        self.assertTrue(export["unpacked"])
        self.assertIn("<key>destination</key><string>upload</string>", export["options"])
        self.assertFalse((self.rig.out / "publish.json").exists(), "the hold asked for the build's tag already")

    def test_a_held_archive_its_record_does_not_name_is_not_uploaded(self):
        ran = self.rig.run("switch.sh", SIGNER_ENV_CHANNEL="phone", STUB_ANSWERS=self.phone_answers(sha="00" * 32))
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("is not the archive the record for contract 12 names", ran.stderr)
        self.assertEqual(self.rig.entries("xcodebuild"), [])
        self.assertEqual(self.rig.entries("security"), [])

    def test_before_the_roll_it_offers_nothing(self):
        self.rig.verdict("held 12 (https://node.example speaks contract 11)")
        ran = self.rig.run("switch.sh", SIGNER_ENV_CHANNEL="stable")
        self.assertNotEqual(ran.returncode, 0)
        self.assertIn("does not answer contract 12 yet", ran.stderr)
        self.assertEqual(self.rig.entries(), [])


if __name__ == "__main__":
    unittest.main()
