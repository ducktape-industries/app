#!/usr/bin/env python3
# The mirror's download page: `download-page.py <staged> <key>=<file>` writes `index.html` in <staged>, listing the app's stable and nightly channel files and the node's release and nightly release.json by the urls each names.
# <key> is the document the calling mirror is about to publish, read from <file>; the others are read from the mirror, each left out while one of its links doesn't answer.
import html
import json
import subprocess
import sys
import time
from pathlib import Path

MIRROR = "https://dl.ducktape.industries/"
APP = {"macos-aarch64": "Mac (Apple silicon)", "linux-x86_64": "Linux (x86_64)"}
NODE = {"linux-x86_64": "Linux (x86_64)", "linux-aarch64": "Linux (arm64)", "macos-aarch64": "Mac (Apple silicon)"}
DOCUMENTS = {
    "app/stable.json": ("app", "Stable"),
    "app/nightly.json": ("app", "Nightly"),
    "ducktape/release.json": ("node", "Node"),
    "ducktape/nightly/release.json": ("node", "Node nightly"),
}


def app_release(key, text):
    released = json.loads(json.loads(text)["manifest"])
    rows = []
    for platform, label in APP.items():
        artifact = released.get("artifacts", {}).get(platform)
        if artifact:
            sha = str(artifact.get("sha256", ""))
            rows.append((label, artifact.get("url") or f"{MIRROR}app/Ducktape-{sha}-{platform}.tar.gz", artifact.get("size"), sha))
    display = released.get("release", {}).get("display", released.get("sequence", ""))
    return display, released.get("published_at", ""), rows


def node_release(key, text):
    released = json.loads(text)
    folder = key.rsplit("/", 1)[0]
    binaries = released.get("binaries") or {platform: {} for platform in NODE}
    rows = [(label, binaries[platform].get("url") or f"{MIRROR}{folder}/ducktape-{platform}",
             binaries[platform].get("size"), str(binaries[platform].get("sha256", "")))
            for platform, label in NODE.items() if platform in binaries]
    published = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(int(released["time"])))
    return str(released.get("commit", ""))[:7], published, rows


def read(key, text):
    try:
        return (app_release if DOCUMENTS[key][0] == "app" else node_release)(key, text)
    except (ValueError, KeyError, TypeError, AttributeError):
        return None


def answers(url, *flags):
    ran = subprocess.run(["curl", "-fsS", *flags, url], capture_output=True, text=True)
    return ran.stdout if ran.returncode == 0 else None


def mirrored(key):
    text = answers(MIRROR + key)
    release = read(key, text) if text else None
    if release and all(answers(url, "-I") is not None for _, url, _, _ in release[2]):
        return release
    return None


def megabytes(size):
    return f"{size / 1_000_000:.0f} MB" if isinstance(size, int) else ""


def section(key, release):
    display, published, rows = release
    items = "".join(f'<li><a class="button" href="{html.escape(url)}">{html.escape(label)}</a> '
                    f'<span class="size">{megabytes(size)}</span>'
                    + (f'<code>sha256 {html.escape(sha)}</code>' if sha else "") + "</li>"
                    for label, url, size, sha in rows)
    about = "the signed channel file the app updates from" if DOCUMENTS[key][0] == "app" else "what this release was built from"
    return (f'<section><h2>{DOCUMENTS[key][1]} <span class="version">{html.escape(str(display))}</span></h2>'
            f'<p class="published">{html.escape(str(published))}</p><ul>{items}</ul>'
            f'<p><a href="{MIRROR}{key}">{key}</a>, {about}</p></section>')


PAGE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Download ducktape</title>
<style>
body {{ font: 16px/1.5 -apple-system, system-ui, sans-serif; max-width: 44rem; margin: 3rem auto; padding: 0 1.25rem; color: #1d1d1f; background: #fff; }}
h1 {{ font-size: 1.75rem; margin-bottom: .25rem; }}
h2 {{ font-size: 1.25rem; margin: 2rem 0 0; }}
.version, .published, .size {{ color: #6e6e73; font-weight: normal; }}
.published {{ margin: 0 0 .75rem; font-size: .875rem; }}
ul {{ list-style: none; padding: 0; }}
li {{ margin: .75rem 0; }}
.button {{ display: inline-block; padding: .5rem 1rem; border-radius: .5rem; background: #1d1d1f; color: #fff; text-decoration: none; margin-right: .5rem; }}
code {{ display: block; font-size: .75rem; color: #6e6e73; word-break: break-all; margin-top: .25rem; }}
@media (prefers-color-scheme: dark) {{ body {{ background: #000; color: #f5f5f7; }} .button {{ background: #f5f5f7; color: #000; }} a {{ color: #9ecbff; }} }}
</style>
</head>
<body>
<h1>Download ducktape</h1>
<p>The newest release of the app on each channel, and of the node. How to install: <a href="https://ducktape.industries/download">ducktape.industries/download</a>.</p>
{sections}
</body>
</html>
"""


def main():
    staged, given = sys.argv[1], sys.argv[2]
    key, path = given.split("=", 1)
    if key not in DOCUMENTS:
        sys.exit(f"download-page: {key} is none of {', '.join(DOCUMENTS)}")
    release = read(key, Path(path).read_text())
    if release is None:
        sys.exit(f"download-page: {path} holds no {key}")
    releases = {name: release if name == key else mirrored(name) for name in DOCUMENTS}
    sections = "".join(section(name, found) for name, found in releases.items() if found)
    (Path(staged) / "index.html").write_text(PAGE.format(sections=sections))


if __name__ == "__main__":
    main()
