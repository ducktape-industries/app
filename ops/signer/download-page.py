#!/usr/bin/env python3
# The mirror's stable links and download page: `download-page.py <channel> <channel file> <other channel file> <upload order> <staged>` writes `aliases` (each archive's name, then the name that always holds the channel's newest) and `index.html` in <staged>; `download-page.py links <channel> <channel file>` prints the stable names a channel file's page section links.
# The page lists stable and nightly from their signed channel files; r2-mirror.sh uploads both after the release.
import html
import json
import sys
from pathlib import Path

CHANNELS = ("stable", "nightly")
PLATFORMS = {"macos-aarch64": "Mac (Apple silicon)", "linux-x86_64": "Linux (x86_64)"}


def alias(channel, platform):
    prefix = "Ducktape" if channel == "stable" else f"Ducktape-{channel}"
    return f"{prefix}-{platform}.tar.gz"


def manifest(path):
    try:
        return json.loads(json.loads(Path(path).read_text())["manifest"])
    except (OSError, ValueError, KeyError, TypeError):
        return None


def aliases(channel, released, order):
    named = []
    for name in Path(order).read_text().split():
        platform = next((platform for platform, artifact in released.get("artifacts", {}).items()
                         if artifact.get("sha256", "") and artifact["sha256"] in name), None)
        if platform is not None:
            named.append(f"{name} {alias(channel, platform)}")
    return named


def megabytes(size):
    return f"{size / 1_000_000:.0f} MB" if isinstance(size, int) else ""


def section(channel, released):
    if released is None:
        return ""
    release = released.get("release", {})
    display = html.escape(str(release.get("display", released.get("sequence", ""))))
    published = html.escape(str(released.get("published_at", "")))
    rows = []
    for platform, label in PLATFORMS.items():
        artifact = released.get("artifacts", {}).get(platform)
        if not artifact:
            continue
        link = html.escape(alias(channel, platform))
        sha = html.escape(str(artifact.get("sha256", "")))
        rows.append(f'<li><a class="button" href="{link}">{html.escape(label)}</a> '
                    f'<span class="size">{megabytes(artifact.get("size"))}</span>'
                    f'<code>sha256 {sha}</code></li>')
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
<p>Each link always holds the newest release of its channel. How to install: <a href="https://ducktape.industries/download">ducktape.industries/download</a>.</p>
{sections}
</body>
</html>
"""


def main():
    if sys.argv[1] == "links":
        channel, channel_file = sys.argv[2:4]
        released = manifest(channel_file) or {}
        for platform in released.get("artifacts", {}):
            if platform in PLATFORMS:
                print(alias(channel, platform))
        return
    channel, channel_file, other_file, order, staged = sys.argv[1:6]
    released = manifest(channel_file)
    if released is None:
        sys.exit(f"download-page: {channel_file} holds no channel manifest")
    staged = Path(staged)
    named = aliases(channel, released, order)
    (staged / "aliases").write_text("".join(f"{line}\n" for line in named))
    other = next(name for name in CHANNELS if name != channel) if channel in CHANNELS else None
    by_channel = {channel: released, other: manifest(other_file) if other else None}
    sections = "".join(section(name, by_channel.get(name)) for name in CHANNELS)
    (staged / "index.html").write_text(PAGE.format(sections=sections))


if __name__ == "__main__":
    main()
