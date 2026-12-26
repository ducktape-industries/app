#!/usr/bin/env python3
# Holds vendor/gpui/Cargo.lock to the versions the root Cargo.lock ships. gpui is a workspace of its own so that
# its own tests run (.forge/workflows/vendored.toml), and a workspace has a lock of its own. The root lock owns
# the versions: a crate cargo would build once for both (the same major version, or the same minor below 1.0) is
# held at one version from one source, or gpui is tested on what we don't ship. A crate its tests alone use is in
# its lock alone.
import sys
import tomllib
from pathlib import Path

COPY = "vendor/gpui/Cargo.lock"


def built_once(version):
    numbers = version.split("+")[0].split("-")[0].split(".")
    return numbers[: next((at for at, number in enumerate(numbers, 1) if number != "0"), len(numbers))]


def held(lock):
    packages = tomllib.loads(Path(lock).read_text())["package"]
    return {(it["name"], *built_once(it["version"])): f'{it["version"]} from {it.get("source", "this repository")}' for it in packages}


ships = held("Cargo.lock")
apart = sorted((crate[0], ships[crate], has) for crate, has in held(COPY).items() if ships.get(crate, has) != has)
wrong = [f"{name}: we ship {shipped}, {COPY} holds {has}" for name, shipped, has in apart]
if wrong:
    wrong += [
        f"derive it again: cp Cargo.lock {COPY} && cargo metadata --format-version 1 --manifest-path vendor/gpui/Cargo.toml > /dev/null",
        "and hold back what is still named: cargo update --manifest-path vendor/gpui/Cargo.toml -p <crate> --precise <what we ship>",
    ]
print("\n".join(wrong) or f"{COPY} holds the versions we ship")
sys.exit(bool(wrong))
