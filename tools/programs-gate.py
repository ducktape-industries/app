#!/usr/bin/env python3
"""The programs gate: the app names a program only where tools/known-programs.txt says what for.

A file names a program when it uses the crate of its role, names that role (`role::IDENTITY`, a literal
asked for as one, a constant that holds one), writes a program's namespaced id, or gives a program a bare id
or holds it against one (`link.program == "blobs"`, a `match` on it). A program's own contract crate asks
what no other program in its role has to answer, so it is listed by itself, as `identity-contract`. Fails on
a name not listed, on a line whose name is gone, on a line with no reason and on such a crate a manifest
links and never uses. Tests, examples and vendor/ are not read, and what is not Rust is read for namespaced
ids alone.

It reads text, so three things pass that a review has to find: a role that travels under another name, a
bare id with no `program` beside it (one handed to a function, or compared under another name), and a method
of the wire that one program alone could ask for. Of the last the wire's own page says what may enter
(programs crates/sdk/view-wire/README.md, "What may enter").

    tools/programs-gate.py          the check
    tools/programs-gate.py --list   every program named, by file
"""

import re
import subprocess
import sys
import tomllib
from pathlib import Path

LIST = "tools/known-programs.txt"
SOURCES = {".rs", ".swift", ".js", ".mjs", ".ts", ".html", ".m", ".mm"}
FEATURE_LIBRARIES = {"mls-view": "mls"}
OF_CORE = "programs|validators|identity|blobs|awaits|egress|scheduler|halo|access|ownership|crosspond|sessions|approvals"
ROLE = re.compile(
    r"\brole::([A-Z][A-Z_]+\b|\*)"
    r'|\b(?:bound|view_in|role_view)\((?:[\w., &]*, )?\s*"([a-z][\w-]*)"'
    r'|\broles,\s*"([a-z][\w-]*)"'
    r'|\bconst [A-Z_]*ROLE[A-Z_]*: &(?:\'static )?str = "([a-z][\w-]*)"'
    rf'|\bconst \w+: &(?:\'static )?str = "({OF_CORE})"'
)
ROLES = re.compile(r"\brole::\{([^}]*)\}")
NAMESPACED = re.compile(r'"[^"\n]*?(?<![\w.-])@?(ducktape-industries/[a-z][\w-]*)')
A_PROGRAM = r"\b\w*(?i:program)\w*\b(?:\(\)|\.(?:as_str|as_ref|as_deref|deref)\(\))*"
AN_ID = r'"(?!program")([a-z][\w-]*)"'
HELD = re.compile(
    rf"{A_PROGRAM}(?:\s*:\s*&(?:'static )?str)?\s*(?:[=!]=|=|:)\s*[&*]*(?:Some\()?{AN_ID}"
    rf"|{AN_ID}\)?\s*[=!]=\s*[&*]*(?:\w+(?:\(\))?\.)*{A_PROGRAM}"
)
MATCHED = re.compile(rf"\bmatch\s+[^{{}};]*{A_PROGRAM}[^{{}};]*(?=\{{)")
AN_ARM = re.compile(rf"{AN_ID}(?=(?:,\s*[\w.]+)*\)*\s*(?:=>|\||if\b))")
ONE_OF = re.compile(rf"\bmatches!\([^,;]*{A_PROGRAM}[^,;]*,[^;]*?\)|\[[^\[\]]*\]\.contains\([^)]*{A_PROGRAM}")
TOKEN = re.compile(
    r'//[^\n]*|/\*.*?\*/|\bb?r(#*)".*?"\1|b?"(?:[^"\\]|\\.)*"|b?\'(?:\\(?:u\{[^}]*\}|x..|.)|[^\'\\\n])\'', re.S
)
TESTS_ALONE = r'(?:test|feature = "test-support"|all\(test\b[^\]]*|any\(test, feature = "test-support"\))'
TEST_ITEM = re.compile(rf"#\[cfg\({TESTS_ALONE}\)\]")


def is_test(path):
    name = path.name
    in_tests = any(part in ("tests", "testdata", "examples") or part.endswith("_tests") for part in path.parts[:-1])
    return in_tests or name.endswith(("tests.rs", "_test.rs")) or ".test." in name


def blank(text):
    return re.sub(r"[^\n]", " ", text)


def without_strings(text):
    return TOKEN.sub(lambda token: blank(token[0]), text)


def shipped(text):
    """The text with its comments and its test items blank, everything else where it was. What is a test item is
    read off a copy whose strings are blank too: a string may say `#[cfg(test)]`, and a `'{'` opens nothing."""
    text = TOKEN.sub(lambda token: blank(token[0]) if token[0].startswith(("//", "/*")) else token[0], text)
    code = without_strings(text)
    end = 0
    for start in [gate.start() for gate in re.finditer(r"#\[cfg\(", code)]:
        item = TEST_ITEM.match(text, start)
        if item and start >= end:
            end = item_end(code, item.end())
            text = text[:start] + blank(text[start:end]) + text[end:]
    return text


def item_end(code, at):
    depth = 0
    for mark in re.compile(r"[{}()\[\];,]").finditer(code, at):
        if mark[0] in "{([":
            depth += 1
        elif mark[0] in "})]":
            depth -= 1
            if depth < 0:
                return mark.start()
            if depth == 0 and mark[0] == "}":
                return mark.end()
        elif depth == 0:
            return mark.end()
    return len(code)


def bare_ids(text):
    """The bare program ids that shipped text gives a program or holds one against."""
    code = without_strings(text)
    ids = {one or other for one, other in HELD.findall(text)}
    for match in MATCHED.finditer(text):
        ids |= set(AN_ARM.findall(text[match.end() : item_end(code, match.end())]))
    for choice in ONE_OF.finditer(text):
        ids |= set(re.findall(AN_ID, choice[0]))
    return ids


def tables(manifest):
    yield manifest.get("dependencies", {})
    for target in manifest.get("target", {}).values():
        yield target.get("dependencies", {})


def contracts(manifest, shared):
    """What each role crate and contract crate a manifest links is called in its code, and the name it is listed by."""
    known = {}
    for table in tables(manifest):
        for alias, entry in table.items():
            entry = entry if isinstance(entry, dict) else {}
            entry = shared.get(alias, {}) if entry.get("workspace") else entry
            package = entry.get("package", alias) if isinstance(entry, dict) else alias
            if package.endswith(("-role", "-contract")):
                known[alias.replace("-", "_")] = package.removesuffix("-role")
            elif package in FEATURE_LIBRARIES:
                known[alias.replace("-", "_")] = FEATURE_LIBRARIES[package]
    return known


def uses(text, alias):
    own = r"\buse (?:crate|super|self)\b[^;]*;"
    imports = re.findall(own, text)
    is_a_module_here = re.search(rf"\bmod {alias}\b", text) or any(re.search(rf"\b{alias}\b(?!::)", line) for line in imports)
    path = rf"(?<![\w:.])::{alias}::" if is_a_module_here else rf"(?<![\w:.])(?:::)?{alias}::|\buse {alias}\b"
    return re.search(path, re.sub(own, "", text))


def named():
    """Every (program, file) the sources name, and every such crate linked and never used."""
    files = subprocess.run(["git", "ls-files", "-z"], check=True, capture_output=True, text=True).stdout.split("\0")
    paths = [path for path in map(Path, files) if path.is_file() and path.parts[0] != "vendor"]
    shared = tomllib.loads(Path("Cargo.toml").read_text())["workspace"].get("dependencies", {})
    crates = {path.parent: contracts(tomllib.loads(path.read_text()), shared) for path in paths if path.name == "Cargo.toml"}
    found, unused = set(), {(crate, alias) for crate, known in crates.items() for alias in known}
    for path in paths:
        if path.suffix not in SOURCES or is_test(path):
            continue
        text = path.read_text(errors="replace")
        text = shipped(text) if path.suffix == ".rs" else text
        found |= {(program, str(path)) for program in NAMESPACED.findall(text)}
        if path.suffix != ".rs":
            continue
        roles = {next(filter(None, role)) for role in ROLE.findall(text)}
        roles |= {role for group in ROLES.findall(text) for role in re.findall(r"[A-Z][A-Z_]+|\*", group)}
        found |= {(program.lower(), str(path)) for program in roles | bare_ids(text)}
        crate = next(folder for folder in path.parents if folder in crates)
        for alias, program in crates[crate].items():
            if uses(text, alias):
                found.add((program, str(path)))
                unused.discard((crate, alias))
    return found, {f"{crates[crate][alias]} in {crate}/Cargo.toml" for crate, alias in unused}


def listed():
    lines = [line for line in Path(LIST).read_text().splitlines() if line and not line.startswith("#")]
    return [(line.split(None, 2) + ["", "", ""])[:3] for line in lines]


def covers(place, file):
    return file.startswith(place) if place.endswith("/") else file == place


def main():
    found, unused = named()
    if "--list" in sys.argv:
        print("\n".join(f"{program} {file}" for program, file in sorted(found)))
        return 0
    known, wrong = listed(), [f"linked and never used: {what}" for what in sorted(unused)]
    for program, file in sorted(found):
        if not any(program == name and covers(place, file) for name, place, _ in known):
            wrong.append(f"not listed: {file} names {program}")
    for name, place, reason in known:
        if not reason:
            wrong.append(f"no reason: {name} {place}")
        if not any(name == program and covers(place, file) for program, file in found):
            wrong.append(f"listed and gone: {name} {place}")
    if wrong:
        print("\n".join(wrong))
        print(f"FAIL  the app names a program where {LIST} does not say what for (ARCHITECTURE.md, What the app does "
              "not know). What a screen or a fact of a program needs, its view and its program do; if only the app can, "
              "list it with why.")
        return 1
    print(f"PASS  every program the app names stands in {LIST} with what for")
    return 0


sys.exit(main())
