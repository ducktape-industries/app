#!/usr/bin/env python3
"""Builds every grammar module and the index the host reads: python3 build.py OUT INDEX KIND.

Each `lang-*` feature is built alone for wasm32, as many at once as the machine has cores, each in a
target dir of its own. One whose link leaves C functions undefined is built again with their `c-*`
shims (`src/c.rs`); one that still does not link, or that imports anything, is left out, and the run
says why. The index names each
module's language, every name and extension that means it, and its blob id as the network frames a
blob of KIND."""
import concurrent.futures, hashlib, json, os, queue, re, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
TARGET = "wasm32-unknown-unknown"
SHIMS = set(re.findall(r"^c-([a-z]+) = ", open(os.path.join(HERE, "Cargo.toml")).read(), re.M))


def leb(data, at):
    value, shift = 0, 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if byte < 0x80:
            return value, at


def imports(data):
    at, found = 8, []
    while at < len(data):
        section, at = data[at], at + 1
        size, at = leb(data, at)
        end = at + size
        if section == 2:
            count, at = leb(data, at)
            for _ in range(count):
                length, at = leb(data, at)
                module = data[at:at + length].decode()
                at += length
                length, at = leb(data, at)
                name = data[at:at + length].decode()
                at += length
                kind, at = data[at], at + 1
                if kind == 0:
                    _, at = leb(data, at)
                elif kind in (1, 2):
                    if kind == 1:
                        at += 1
                    flags, at = data[at], at + 1
                    _, at = leb(data, at)
                    if flags & 1:
                        _, at = leb(data, at)
                else:
                    at += 2
                found.append(f"{module}.{name}")
        at = end
    return found


def languages():
    text = open(os.path.join(HERE, "Cargo.toml")).read()
    return re.findall(r"^lang-([a-z0-9_-]+) = ", text, re.M)


def build(language, targets):
    target = targets.get()
    try:
        return built_in(language, target)
    finally:
        targets.put(target)


def built_in(language, target):
    missing = []
    for _ in range(2):
        wanted = ",".join([f"lang-{language}"] + [f"c-{name}" for name in missing])
        env = dict(os.environ, GRAMMAR=language, CARGO_TARGET_DIR=target)
        done = subprocess.run(
            ["cargo", "build", "-q", "--locked", "--release", "--target", TARGET,
             "--no-default-features", "--features", wanted],
            cwd=HERE, env=env, capture_output=True, text=True)
        if done.returncode == 0:
            module = open(os.path.join(target, TARGET, "release", "grammar.wasm"), "rb").read()
            needed = imports(module)
            return language, (None if needed else module), needed
        undefined = sorted(set(re.findall(r"undefined symbol: (\S+)", done.stderr)))
        unshimmed = [name for name in undefined if name not in SHIMS]
        if missing or unshimmed or not undefined:
            return language, None, undefined or done.stderr.strip().splitlines()[-1:]
        missing = undefined


def arborium_sources():
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=HERE, check=True, capture_output=True).stdout)
    package = next(p for p in meta["packages"] if p["name"] == "arborium")
    return os.path.dirname(package["manifest_path"])


def names(built):
    src = os.path.join(arborium_sources(), "src")
    table = {language: {language} for language in built}
    lib = open(os.path.join(src, "lib.rs")).read()
    detect = lib[lib.index("pub fn detect_language"):]
    for name, language in re.findall(r'"([^"]+)" => "([^"]+)",', detect):
        table.get(language, set()).add(name.lower())
    aliases = open(os.path.join(src, "store.rs")).read()
    for name, language in re.findall(r'"([^"]+)" => Cow::Borrowed\("([^"]+)"\)', aliases):
        table.get(language, set()).add(name.lower())
    return table


def main():
    out, index_path, kind = sys.argv[1], sys.argv[2], sys.argv[3]
    os.makedirs(out, exist_ok=True)
    base = os.environ.get("CARGO_TARGET_DIR", os.path.join(HERE, "target"))
    workers = os.cpu_count() or 1
    targets = queue.Queue()
    for worker in range(workers):
        targets.put(os.path.join(base, f"worker-{worker}"))
    built, left_out = {}, {}
    with concurrent.futures.ThreadPoolExecutor(workers) as pool:
        asked = [pool.submit(build, language, targets) for language in languages()]
        for done in concurrent.futures.as_completed(asked):
            language, module, why = done.result()
            if module is None:
                left_out[language] = why
                print("left out", language, *why, flush=True)
                continue
            open(os.path.join(out, f"{language}.wasm"), "wb").write(module)
            framed = f"{kind} {len(module)}\0".encode() + module
            built[language] = hashlib.sha256(framed).hexdigest()
            print(language, len(module), built[language], flush=True)
    table = names(built)
    index = {"kind": kind, "languages": [
        {"language": language, "names": sorted(table[language]), "module": blob}
        for language, blob in sorted(built.items())]}
    open(index_path, "w").write(json.dumps(index, indent=1) + "\n")
    print(f"built {len(built)}, left out {len(left_out)}", flush=True)


main()
