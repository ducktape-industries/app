#!/usr/bin/env python3
# The mirror's download page: `download-page.py <staged> <key>=<file>` writes `index.html` in <staged>, in the publisher's site's look, listing the app's stable and development channel files (each platform's archive, and its installer where one is signed) and the node's release.json, by the urls each names.
# <key> is the document the calling mirror is about to publish, read from <file>; the others are read from the mirror, each left out while one of its links doesn't answer.
import html
import json
import subprocess
import sys
import time
from pathlib import Path

NAMED = (Path(__file__).resolve().parents[2] / "publisher.env").read_text().splitlines()
PUBLISHER = dict(line.split("=", 1) for line in NAMED if not line.startswith("#"))
MIRROR = PUBLISHER["DOWNLOADS"] + "/"
SITE = PUBLISHER["SITE"]
HOST = SITE.removeprefix("https://")
APP = {"macos-aarch64": "Mac (Apple silicon)", "linux-x86_64": "Linux (x86_64)"}
NODE = {"linux-x86_64": "Linux (x86_64)", "linux-aarch64": "Linux (arm64)", "macos-aarch64": "Mac (Apple silicon)"}
DOCUMENTS = {
    "app/stable.json": ("app", "app-stable", "Stable"),
    "app/development.json": ("app", "app-development", "Development"),
    "ducktape/release.json": ("node", "node-release", "Release"),
}
GROUPS = {
    "app": ("The app", 'For Mac and Linux. Once installed it keeps itself up to date on the channel you pick in Settings › Updates. '
            f'How to install: <a href="{SITE}/download">{HOST}/download</a>.'),
    "node": ("The node", 'The <code>ducktape</code> binary, which runs a network or joins one. '
             f'How to start one: <a href="{SITE}/start">{HOST}/start</a>.'),
}
WHEN = "%-d %b %Y, %H:%M UTC"


def app_release(key, text):
    released = json.loads(json.loads(text)["manifest"])
    rows = []
    for platform, label in APP.items():
        artifact = released.get("artifacts", {}).get(platform)
        installer = released.get("installers", {}).get(platform)
        if installer:
            sha = str(installer.get("sha256", ""))
            rows.append((f"{label} · .dmg", installer["url"], installer.get("size"), sha))
        if artifact:
            sha = str(artifact.get("sha256", ""))
            rows.append((f"{label} · .tar.gz" if installer else label,
                         artifact.get("url") or f"{MIRROR}app/Ducktape-{sha}-{platform}.tar.gz", artifact.get("size"), sha))
    display = released.get("release", {}).get("display", released.get("sequence", ""))
    published_at = released.get("published_at")
    published = time.strftime(WHEN, time.strptime(published_at, "%Y-%m-%dT%H:%M:%SZ")) if published_at else ""
    return display, published, rows


def node_release(key, text):
    released = json.loads(text)
    folder = key.rsplit("/", 1)[0]
    binaries = released.get("binaries") or {platform: {} for platform in NODE}
    rows = [(label, binaries[platform].get("url") or f"{MIRROR}{folder}/ducktape-{platform}",
             binaries[platform].get("size"), str(binaries[platform].get("sha256", "")))
            for platform, label in NODE.items() if platform in binaries]
    published = time.strftime(WHEN, time.gmtime(max(int(at) for source, at in released.items() if source == "time" or source.endswith("_time"))))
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


def short(sha):
    return f"{sha[:8]}…{sha[-8:]}" if len(sha) > 16 else sha


def build(label, url, size, sha):
    meta = f"<small>{megabytes(size)}</small>" if megabytes(size) else ""
    check = f'<code class="sha" title="sha256 {html.escape(sha)}">sha256 {html.escape(short(sha))}</code>' if sha else ""
    return (f'<li class="build"><a class="get" href="{html.escape(url)}"><span><b>{html.escape(label)}</b>{meta}</span>'
            f'<span class="arrow" aria-hidden="true">↓</span></a>{check}</li>')


def section(key, release):
    kind, anchor, title = DOCUMENTS[key]
    display, published, rows = release
    when = f"{html.escape(published)} · " if published else ""
    sums = "\n".join(f"{sha}  {url.rsplit('/', 1)[1]}" for _, url, _, sha in rows if sha)
    listed = f'<details class="sums"><summary>sha256, as shasum -c reads it</summary><pre>{html.escape(sums)}</pre></details>' if sums else ""
    return (f'<section id="{anchor}"><h3>{title} <span class="version">{html.escape(str(display))}</span></h3>'
            f'<p class="when">{when}<a href="{MIRROR}{key}">{key.rsplit("/", 1)[1]}</a></p>'
            f'<ul class="builds">{"".join(build(*row) for row in rows)}</ul>{listed}</section>')


def groups(releases):
    for kind, (title, about) in GROUPS.items():
        sections = "".join(section(key, found) for key, found in releases.items() if found and DOCUMENTS[key][0] == kind)
        if sections:
            yield f'<h2 id="{kind}">{title}</h2><p class="about">{about}</p>{sections}'



PAGE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<title>All builds · {host}</title>
<meta property="og:site_name" content="Ducktape">
<meta property="og:type" content="website">
<meta property="og:title" content="All builds · {host}">
<meta property="og:description" content="The newest build of the Ducktape app and of its node, on each channel.">
<meta property="og:image" content="{site}/cards/duck.jpg">
<meta property="og:image:alt" content="A white duck hangs on a black wall, held there by one strip of blue tape.">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="600">
<meta name="twitter:card" content="summary_large_image">
<link rel="icon" href="{site}/favicon.svg" type="image/svg+xml">
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=IBM+Plex+Mono&family=Instrument+Sans:wght@500&display=swap">
<style>
  :root {{ --bg: #FFFFFF; --ink: #111111; --muted: #6B6B6B; --rule: #E4E4E4; --tile: #FAFAFA; --tape: #2A5FFF; --sans: "Instrument Sans", system-ui, sans-serif; --mono: "IBM Plex Mono", ui-monospace, monospace; }}
  @media (prefers-color-scheme: dark) {{ :root {{ --bg: #111111; --ink: #EDEDED; --muted: #8F8F8F; --rule: #2A2A2A; --tile: #181818; color-scheme: dark; }} }}
  html {{ -webkit-text-size-adjust: 100%; text-size-adjust: 100%; }}
  body {{ margin: 0; background: var(--bg); color: var(--ink); font: 1rem/1.55 var(--sans); padding-inline: clamp(1rem, 4vw, 2.5rem); padding-block: 1.25rem 2rem; }}
  header {{ font: 500 1.0625rem/1 var(--sans); letter-spacing: -0.01em; display: flex; justify-content: space-between; align-items: baseline; gap: 1rem; }}
  header a {{ color: var(--ink); text-decoration: none; }}
  header a:hover, header a:focus-visible {{ text-decoration: underline; text-underline-offset: 0.2em; }}
  header span {{ color: var(--muted); }}
  header nav {{ display: flex; gap: 1.25rem; font-size: 0.875rem; }}
  header svg {{ height: 1.4em; width: 1.4em; margin: -0.3em 0.3em -0.3em 0; vertical-align: -0.2em; }}
  main, footer {{ max-width: 52rem; margin-inline: auto; }}
  main {{ margin-top: clamp(2.5rem, 8vw, 5rem); }}
  a {{ color: inherit; text-underline-offset: 0.2em; }}
  code {{ font-family: var(--mono); }}
  .eyebrow {{ font: 0.75rem/1 var(--mono); color: var(--muted); margin: 0 0 1rem; }}
  h1 {{ font: 500 clamp(2.25rem, 6vw, 3.5rem)/1.02 var(--sans); letter-spacing: -0.035em; margin: 0 0 1rem; }}
  .lede {{ color: var(--muted); font-size: 1.0625rem; max-width: 34rem; margin: 0; }}
  h2 {{ font: 500 1.5rem/1.2 var(--sans); letter-spacing: -0.02em; margin: clamp(3rem, 8vw, 4.5rem) 0 0.375rem; }}
  .about {{ color: var(--muted); max-width: 36rem; margin: 0; }}
  section {{ margin-top: 1.75rem; }}
  section > h3 {{ display: flex; align-items: center; gap: 0.5rem; font: 500 1rem/1.3 var(--sans); margin: 0; }}
  section > h3::before {{ content: ""; width: 0.5rem; height: 0.5rem; border-radius: 50%; background: var(--tape); }}
  section[id$="-development"] > h3::before {{ background: none; box-shadow: inset 0 0 0 1.5px var(--muted); }}
  .version {{ font: 0.8125rem/1 var(--mono); color: var(--muted); }}
  .when {{ font: 0.75rem/1.4 var(--mono); color: var(--muted); margin: 0.25rem 0 0.75rem 1rem; }}
  .builds {{ list-style: none; padding: 0; margin: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 15rem), 1fr)); gap: 0.75rem; }}
  .build {{ display: flex; flex-direction: column; border: 1px solid var(--rule); border-radius: 0.75rem; background: var(--tile); }}
  .build:hover, .build:focus-within {{ border-color: var(--ink); }}
  .get {{ flex: 1; display: flex; justify-content: space-between; align-items: center; gap: 1rem; padding: 1rem 1rem 1rem 1.125rem; text-decoration: none; }}
  .get b {{ display: block; font-weight: 500; }}
  .get small {{ display: block; font: 0.75rem/1.4 var(--mono); color: var(--muted); margin-top: 0.125rem; }}
  .arrow {{ flex: none; display: grid; place-items: center; width: 2.25rem; height: 2.25rem; border-radius: 50%; background: var(--tape); color: #FFFFFF; font-size: 1.125rem; }}
  .sha {{ margin-top: -0.375rem; padding: 0 1.125rem 0.875rem; font-size: 0.6875rem; line-height: 1.4; color: var(--muted); }}
  .sums {{ margin: 0.625rem 0 0 1rem; }}
  .sums summary {{ cursor: pointer; font: 0.75rem/1.4 var(--mono); color: var(--muted); }}
  .sums pre {{ font: 0.6875rem/1.7 var(--mono); color: var(--muted); overflow-x: auto; margin: 0.5rem 0 0; }}
  footer {{ margin-top: 3.5rem; padding-top: 1.25rem; border-top: 1px solid var(--rule); display: flex; flex-wrap: wrap; justify-content: space-between; gap: 0.5rem 1.5rem; font: 0.75rem/1.4 var(--mono); color: var(--muted); }}
</style>
</head>
<body>
<header><a href="{site}/"><svg viewBox="-10 8 1249 1249" aria-hidden="true"><path fill="currentColor" fill-rule="evenodd" stroke="currentColor" stroke-width="14" stroke-linejoin="round" d="M899 57C944 57 966 76 988 104C1010 134 1036 149 1072 162C1094 170 1106 176 1106 185C1106 194 1090 194 1064 192C1030 189 992 181 962 181C922 181 891 203 891 236C891 262 908 276 924 297C958 342 972 380 972 422C972 500 926 590 842 673L800 738L748 746C712 780 692 804 681 824C671 842 673 862 677 882C682 908 688 928 691 956C694 980 706 996 722 1016C738 1037 746 1056 745 1077C722 1074 710 1088 699 1115C684 1092 664 1074 637 1080C633 1058 636 1042 642 1022C648 1000 653 986 654 970C655 950 654 930 652 916C651 910 650 903 648 896C642 870 632 848 640 824C612 846 592 859 574 872C544 894 538 930 539 986C540 1010 538 1024 539 1038C541 1064 552 1084 564 1108C576 1132 583 1148 580 1167C560 1162 546 1174 531 1208C514 1178 492 1158 465 1164C459 1136 468 1114 480 1090C487 1074 493 1064 495 1054C504 1030 507 1000 507 970L507 902C472 924 420 934 370 926C312 916 262 892 214 896C176 899 146 895 123 885C160 862 186 838 206 806C232 764 250 718 270 674C294 624 340 566 386 526L440 480L520 428C552 398 584 374 621 357C662 339 706 331 754 328C782 326 795 312 788 286C780 260 770 240 770 205C770 120 828 57 899 57ZM880 106a36 36 0 1 0 72 0a36 36 0 1 0 -72 0Z"/><path fill="#2A5FFF" d="M344 243L1014 825L916 938L246 356Z"/></svg>{name}<span>.{under}</span></a><nav><a href="{site}/download">Download</a><a href="{site}/app">Enter app</a></nav></header>
<main>
<p class="eyebrow">{mirror}</p>
<h1>All builds</h1>
<p class="lede">The newest build on each channel. Stable is the release, built once at each stable cut of main; development, which the app alone has, is built as changes land.</p>
{groups}
</main>
<footer><span>Each link is the one its signed file names.</span><a href="{site}/">{host}</a></footer>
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
    (Path(staged) / "index.html").write_text(PAGE.format(groups="".join(groups(releases)), site=SITE, host=HOST, name=HOST.partition(".")[0], under=HOST.partition(".")[2], mirror=MIRROR.removeprefix("https://").rstrip("/")))


if __name__ == "__main__":
    main()
