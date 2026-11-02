#!/usr/bin/env python3
# The mirror's download page: `download-page.py <channel> <channel file> <other channel file> <staged>` writes `index.html` in <staged>, listing stable and nightly by the archive urls their signed channel files name; `download-page.py links <channel file>` prints the urls a channel file's section links.
# r2-mirror.sh uploads the page after the release; a channel file published before urls has its archives linked by the mirror's names for them.
import html
import json
import sys
from pathlib import Path

MIRROR = "https://dl.ducktape.industries/app/"
CHANNELS = ("stable", "nightly")
PLATFORMS = {"macos-aarch64": "Mac (Apple silicon)", "linux-x86_64": "Linux (x86_64)"}


def manifest(path):
    try:
        return json.loads(json.loads(Path(path).read_text())["manifest"])
    except (OSError, ValueError, KeyError, TypeError):
        return None


def archives(released):
    for platform, label in PLATFORMS.items():
        artifact = (released or {}).get("artifacts", {}).get(platform)
        if artifact:
            sha = str(artifact.get("sha256", ""))
            yield label, artifact, artifact.get("url") or f"{MIRROR}Ducktape-{sha}-{platform}.tar.gz"


def megabytes(size):
    return f"{size / 1_000_000:.0f} MB" if isinstance(size, int) else ""


def section(channel, released):
    if released is None:
        return ""
    release = released.get("release", {})
    display = html.escape(str(release.get("display", released.get("sequence", ""))))
    published = html.escape(str(released.get("published_at", "")))
    rows = [f'<li><a class="button" href="{html.escape(url)}">{html.escape(label)}</a> '
            f'<span class="size">{megabytes(artifact.get("size"))}</span>'
            f'<code>sha256 {html.escape(str(artifact.get("sha256", "")))}</code></li>'
            for label, artifact, url in archives(released)]
    title = "Stable" if channel == "stable" else "Nightly"
    return (f'<section><h2>{title} <span class="version">{display}</span></h2>'
            f'<p class="published">{published}</p><ul>{"".join(rows)}</ul>'
            f'<p><a href="{channel}.json">{channel}.json</a>, the signed channel file the app updates from</p></section>')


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
<p>The newest release of each channel. How to install: <a href="https://ducktape.industries/download">ducktape.industries/download</a>.</p>
{sections}
</body>
</html>
"""


def main():
    if sys.argv[1] == "links":
        for _, _, url in archives(manifest(sys.argv[2])):
            print(url)
        return
    channel, channel_file, other_file, staged = sys.argv[1:5]
    released = manifest(channel_file)
    if released is None:
        sys.exit(f"download-page: {channel_file} holds no channel manifest")
    other = next(name for name in CHANNELS if name != channel) if channel in CHANNELS else None
    by_channel = {channel: released, other: manifest(other_file) if other else None}
    sections = "".join(section(name, by_channel.get(name)) for name in CHANNELS)
    (Path(staged) / "index.html").write_text(PAGE.format(sections=sections))


if __name__ == "__main__":
    main()
