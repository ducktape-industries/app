#!/usr/bin/env python3
"""Builds every grammar module the app carries and packs it: python3 build.py [ROOT], this checkout if omitted.
Or builds the languages it is given for a network's program to carry: python3 build.py OUT LANGUAGE..., which writes
each module as it is, `<language>.wasm`, and `LICENSES.txt`.

Each `lang-*` feature is built alone for wasm32, as many at once as the machine has cores, each in a
target dir of its own. One whose link leaves C functions undefined is built again with their `c-*`
shims (`src/c.rs`); one that still does not link, or that imports anything, fails the build, which
says why and writes nothing.

Every module holds the same runtime beside its grammar, so the smallest is packed alone, as
`shared.zst`, and each is packed against it. Written under ROOT:
- `assets/grammars/<language>.zst` and `shared.zst`, and `LICENSES.txt`, each grammar's crate, license and source;
- `crates/host/src/code/grammars.json`: each language, every name and extension that means it, and the
  sha256 of its module;
- `crates/host/src/code/packed.rs`: the packed files as the app holds them."""
import concurrent.futures, hashlib, json, os, queue, re, shutil, subprocess, sys, tempfile, tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
TARGET = "wasm32-unknown-unknown"
SHIMS = set(re.findall(r"^c-([a-z]+) = ", open(os.path.join(HERE, "Cargo.toml")).read(), re.M))
SHARED = "shared"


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
    """Each language, and the crate its feature takes its grammar from."""
    text = open(os.path.join(HERE, "Cargo.toml")).read()
    taken = re.findall(r'^lang-([a-z0-9_-]+) = \["(arborium/lang-|dep:)([a-z0-9_-]+)"\]', text, re.M)
    return {language: f"arborium-{crate}" if by == "arborium/lang-" else crate for language, by, crate in taken}


def apart():
    """The languages of the crate the app does not carry."""
    with open(os.path.join(HERE, "Cargo.toml"), "rb") as manifest:
        return tomllib.load(manifest)["package"]["metadata"]["apart"]


def crates():
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--all-features"],
        cwd=HERE, check=True, capture_output=True).stdout)
    return {package["name"]: package for package in meta["packages"]}


def folder(crate):
    return os.path.dirname(crate["manifest_path"])


def c_flags(listed):
    """just's scanner refuses to compile without assertions, which zig's cc turns off at -Oz; nginx's crate is not
    arborium's, so it is told where arborium's C headers are; and WGSL's scanner holds a log line nothing calls,
    written with a sprintf no header here declares."""
    return {
        "just": "-UNDEBUG",
        "nginx": "-I" + os.path.join(folder(listed["arborium-sysroot"]), "wasm-sysroot"),
        "wgsl": "-Dsprintf(...)=0",
    }


def neutral_paths():
    named = {
        os.environ.get("CARGO_HOME", os.path.join(os.path.expanduser("~"), ".cargo")): "/cargo",
        HERE: "/grammars",
        os.environ.get("CRATES"): "/cargo/registry/src",
    }
    return " ".join(f"--remap-path-prefix={path}={name}" for path, name in named.items() if path)


def build(language, flags, targets):
    target = targets.get()
    try:
        return built_in(language, flags, target)
    finally:
        targets.put(target)


def built_in(language, flags, target):
    missing = []
    for _ in range(2):
        wanted = ",".join([f"lang-{language}"] + [f"c-{name}" for name in missing])
        env = dict(os.environ, GRAMMAR=language, CARGO_TARGET_DIR=target, RUSTFLAGS=neutral_paths(),
                   CFLAGS_wasm32_unknown_unknown=flags)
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
            return language, None, undefined or done.stderr.strip().splitlines()[-20:]
        missing = undefined


def built_modules(listed, wanted):
    base = os.environ.get("CARGO_TARGET_DIR", os.path.join(HERE, "target"))
    workers = os.cpu_count() or 1
    targets = queue.Queue()
    for worker in range(workers):
        targets.put(os.path.join(base, f"worker-{worker}"))
    built, failed, flags = {}, [], c_flags(listed)
    with concurrent.futures.ThreadPoolExecutor(workers) as pool:
        asked = [pool.submit(build, language, flags.get(language, ""), targets) for language in wanted]
        for done in concurrent.futures.as_completed(asked):
            language, module, why = done.result()
            if module is None:
                failed.append("\n".join([f"{language} was not built:", *why]))
                continue
            built[language] = module
            print("built", language, len(module), flush=True)
    if failed:
        sys.exit("\n".join(failed))
    return dict(sorted(built.items()))


def names(built, arborium):
    src = os.path.join(folder(arborium), "src")
    table = {language: {language} for language in built}
    lib = open(os.path.join(src, "lib.rs")).read()
    detect = lib[lib.index("pub fn detect_language"):]
    for name, language in re.findall(r'"([^"]+)" => "([^"]+)",', detect):
        table.get(language, set()).add(name.lower())
    aliases = open(os.path.join(src, "store.rs")).read()
    for name, language in re.findall(r'"([^"]+)" => Cow::Borrowed\("([^"]+)"\)', aliases):
        table.get(language, set()).add(name.lower())
    return table


def packed(built, out):
    smallest = min(built, key=lambda language: (len(built[language]), language))
    zstd = ["zstd", "-q", "-f", "--ultra", "-22"]
    with tempfile.TemporaryDirectory() as raw:
        shared = os.path.join(raw, SHARED)
        open(shared, "wb").write(built[smallest])
        subprocess.run([*zstd, shared, "-o", os.path.join(out, f"{SHARED}.zst")], check=True)
        for language, module in built.items():
            whole, small = os.path.join(raw, language), os.path.join(out, f"{language}.zst")
            open(whole, "wb").write(module)
            subprocess.run([*zstd, f"--patch-from={shared}", whole, "-o", small], check=True)
            print("packed", language, os.path.getsize(small), flush=True)
    print("packed", sum(os.path.getsize(os.path.join(out, name)) for name in os.listdir(out)), "bytes, against", smallest)


def licenses(built, listed):
    lines = ["Each grammar packed here, the crate it was built from, its license and where its source is.", ""]
    for language in built:
        crate = listed[languages()[language]]
        readme = open(os.path.join(folder(crate), "README.md")).read()
        upstream = re.search(r"^\| \*\*Repository\*\* \| \[[^]]*\]\(([^)]+)\)", readme, re.M)
        source = upstream[1] if upstream else crate["repository"]
        lines.append(f"{language}: {crate['name']} {crate['version']}, {crate['license']}, {source}")
    return "\n".join(lines) + "\n"


def held(files):
    arms = [f'        "{file}" => include_bytes!("../../../../assets/grammars/{file}.zst"),' for file in files]
    return "\n".join([
        "//! Every grammar's packed module as the app holds it, written by grammars/build.py.",
        "",
        "pub fn packed(file: &str) -> Option<&'static [u8]> {",
        "    Some(match file {",
        *arms,
        "        _ => return None,",
        "    })",
        "}",
        "",
    ])


def main():
    root = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else os.path.dirname(HERE)
    listed, given = crates(), sys.argv[2:]
    if given:
        built = built_modules(listed, given)
        os.makedirs(root, exist_ok=True)
        for language, module in built.items():
            open(os.path.join(root, f"{language}.wasm"), "wb").write(module)
        open(os.path.join(root, "LICENSES.txt"), "w").write(licenses(built, listed))
        return
    built = built_modules(listed, [language for language in languages() if language not in apart()])
    assets, code = os.path.join(root, "assets/grammars"), os.path.join(root, "crates/host/src/code")
    shutil.rmtree(assets, ignore_errors=True)
    for folder in (assets, code):
        os.makedirs(folder, exist_ok=True)
    packed(built, assets)
    open(os.path.join(assets, "LICENSES.txt"), "w").write(licenses(built, listed))
    table = names(built, listed["arborium"])
    index = {"languages": [
        {"language": language, "names": sorted(table[language]), "module": hashlib.sha256(module).hexdigest()}
        for language, module in built.items()]}
    open(os.path.join(code, "grammars.json"), "w").write(json.dumps(index, indent=1) + "\n")
    open(os.path.join(code, "packed.rs"), "w").write(held([*built, SHARED]))


main()
