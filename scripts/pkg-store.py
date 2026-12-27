#!/usr/bin/env python3
"""Package store: reuse recipes already built for main (#985).

Run by scripts/build-image.sh in the upstream checkout (the folder with
recipes/ and repo/), only when REDOX_PKG_STORE names a folder (lab.env on
the build host). Without it build-image.sh never calls this script.

    pkg-store.py restore --store DIR --config FS --log FILE
    pkg-store.py export  --store DIR --config FS --build-id ID [--stamp-only]

A recipe's key is the hash of everything its package is made from: the
cookbook commit, every file of the recipe folder as build-image.sh left it
(the pinned recipe.toml with its patch list, the patches it lists, service
files),
the files of a `path` source (tools/<name>/, an experiment's local
program), the rule the build wants for it (source or binary), and the keys
of its build dependencies and of relibc, which every static program links.
The same key means the same inputs, so the package main built is the one
this build would make.

export, after every build with a store, stamps each recipe's target/ with
its key (target/.../.redox-rpi-store-key); without --stamp-only it also
saves each cooked recipe's result under
DIR/<recipe>/<key>.tar with a .json next to it (build ID, date): the
package (stage*.pkgar, stage*.toml), auto_deps.toml, source_info.toml,
source.pkgar (a binary package), the unpacked stage/ of kernel, relibc and
bootloader (the manifest hashes files in it) and the recipe's sysroot/, which the cookbook checks against its dependencies'
packages (sysroot/.tags). Not build/ and not the unpacked stage/. Entries
not used for 30 days go.

restore, right before the cook, puts the saved result back for every recipe
of this build whose key is in the store and whose target/ does not already
hold it, after the cookbook's own fetch of its source (fetch_sources), with
fresh mtimes, so the cookbook takes it as cached and only
cooks the rest. It writes FILE: one line "<recipe> store <build ID>" per
recipe taken from the store.

The packages are signed with the cookbook's local build key
(build/id_ed25519*.toml, not the repository's signing key). The store keeps
the key of the build that filled it; a clone with another key takes that
one over once, and its old packages, signed with the other key, are
removed so that they are built again or restored.
"""
import argparse
import glob
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tarfile
import time
import tomllib

TARGET = "aarch64-unknown-redox"
# Raise when the key changes meaning: older store entries then simply miss.
KEY_VERSION = 1
KEEP_DAYS = 30
# The manifest hashes files of these recipes' unpacked stage/ ([outputs]).
UNPACKED = {"kernel", "relibc", "bootloader"}
SKIP_NAMES = {"source", "target", "source.tmp", "target.tmp"}


def repo(*args):
    out = subprocess.run(["./target/release/repo", *args], capture_output=True, text=True,
                         env={**os.environ, "CI": "1"})
    if out.returncode != 0:
        sys.exit(f"pkg-store: repo {' '.join(args)} failed:\n{out.stderr}")
    return out.stdout


def load_rules(path, seen=None):
    """The [packages] values of a filesystem config, its includes first."""
    seen = seen if seen is not None else set()
    path = os.path.abspath(path)
    if path in seen:
        return {}
    seen.add(path)
    with open(path, "rb") as f:
        conf = tomllib.load(f)
    rules = {}
    for inc in conf.get("include", []):
        rules.update(load_rules(os.path.join(os.path.dirname(path), inc), seen))
    for name, value in conf.get("packages", {}).items():
        rules[name] = value if isinstance(value, str) else json.dumps(value, sort_keys=True)
    return rules


def hash_tree(h, root, skip_top=(), keep=lambda rel: True):
    """Paths and contents of every file below root, in a fixed order."""
    for dirpath, dirnames, filenames in os.walk(root):
        rel = os.path.relpath(dirpath, root)
        dirnames[:] = sorted(d for d in dirnames
                             if d != ".git" and not (rel == "." and d in skip_top))
        for name in sorted(filenames):
            if name.startswith(".redox-rpi-") or name.endswith((".orig", ".rej")):
                continue
            if not keep(os.path.normpath(os.path.join(rel, name))):
                continue
            full = os.path.join(dirpath, name)
            h.update(os.path.join(rel, name).encode() + b"\0")
            if os.path.islink(full):
                h.update(b"link:" + os.readlink(full).encode())
            else:
                with open(full, "rb") as f:
                    h.update(hashlib.sha256(f.read()).digest())


def toolchain_id():
    """The toolchain a package is built with: the archives pinned in
    config/toolchain.lock and the flags build-image.sh adds (-lgcc; the
    path maps of #1029 in CPPFLAGS and for scripts/rustc-remap.sh).
    Neither is in a recipe, so without this a package built with one
    toolchain was taken for a build with another (#1634)."""
    lock = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "config", "toolchain.lock")
    h = hashlib.sha256()
    try:
        with open(lock) as f:
            for line in f:
                if line.strip() and not line.startswith("#"):
                    h.update(" ".join(line.split()).encode() + b"\n")
    except FileNotFoundError:
        h.update(b"no lock\n")
    # The path maps build-image.sh adds (#1029) name this clone and the home
    # directory; a key must not, so every clone shares the same store entries.
    for var in ("RUSTFLAGS", "CPPFLAGS", "REDOX_RPI_REMAP_RUSTFLAGS"):
        h.update(var.lower().encode() + b" " + neutral_paths(os.environ.get(var, "")).encode() + b"\n")
    return h.hexdigest()


def neutral_paths(flags):
    """flags with this clone's root, the cargo home and the home directory
    replaced by placeholders, longest first."""
    root = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
    home = os.path.expanduser("~")
    cargo = os.environ.get("CARGO_HOME") or os.path.join(home, ".cargo")
    for path, name in sorted(((root, "<root>"), (cargo, "<cargo>"), (home, "<home>")),
                             key=lambda p: -len(p[0])):
        flags = flags.replace(path + "=", name + "=")
    return flags


class Keys:
    def __init__(self, names, rules):
        self.cookbook = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True,
                                       text=True, check=True).stdout.strip()
        self.toolchain = toolchain_id()
        self.rules = rules
        self.paths = {}
        self.cache = {}
        self.add_paths(names)

    def add_paths(self, names):
        names = [n for n in names if n not in self.paths]
        if names:
            for line in repo("find", *names).split():
                self.paths.setdefault(os.path.basename(line), line)

    def recipe(self, name):
        path = self.paths.get(name)
        if not path:
            return None, {}
        with open(os.path.join(path, "recipe.toml"), "rb") as f:
            return path, tomllib.load(f)

    def key(self, name, stack=()):
        if name in self.cache:
            return self.cache[name]
        if name in stack:
            return "cycle:" + name
        path, rec = self.recipe(name)
        if path is None:
            return None
        h = hashlib.sha256()
        h.update(f"key {KEY_VERSION}\ncookbook {self.cookbook}\ntoolchain {self.toolchain}\n"
                 f"rule {self.rules.get(name, 'binary')}\n".encode())
        src = rec.get("source", {})
        # Patch files the recipe does not list (left by another build's
        # experiments) change nothing in the package.
        listed = set(src.get("patches", []))
        hash_tree(h, path, skip_top=SKIP_NAMES,
                  keep=lambda rel: not rel.endswith(".patch") or rel in listed)
        if "path" in src:
            local = os.path.normpath(os.path.join(path, src["path"]))
            if os.path.isdir(local):
                hash_tree(h, local, skip_top=("target",))
        deps = []
        build = rec.get("build", {})
        for dep in build.get("dependencies", []) + build.get("dev-dependencies", []) \
                + build.get("dev_dependencies", []):
            deps.append(dep.removeprefix("host:"))
        if "same_as" in src:
            deps.append(os.path.basename(os.path.normpath(os.path.join(path, src["same_as"]))))
        if name != "relibc":
            deps.append("relibc")
        self.add_paths(deps)
        for dep in sorted(set(deps)):
            h.update(f"dep {dep} {self.key(dep, stack + (name,))}\n".encode())
        self.cache[name] = h.hexdigest()[:32]
        return self.cache[name]


def cook_names(config):
    out = repo("cook-list", f"--filesystem={config}", "--repo-binary",
               "--with-package-deps", "--display=name")
    return sorted(set(out.split()))


def target_dir(path):
    return os.path.join(path, "target", TARGET)


def stamp_path(path):
    return os.path.join(target_dir(path), ".redox-rpi-store-key")


def adopt_key(store):
    """Use the store's build key; drop packages signed with another one."""
    src = os.path.join(store, "build-key")
    pub = "build/id_ed25519.pub.toml"
    if not os.path.isfile(os.path.join(src, "id_ed25519.pub.toml")):
        return
    with open(os.path.join(src, "id_ed25519.pub.toml"), "rb") as f:
        theirs = f.read()
    try:
        with open(pub, "rb") as f:
            ours = f.read()
    except OSError:
        ours = None
    if ours == theirs:
        return
    print("pkg-store: taking over the store's build key; packages signed with the old key go",
          file=sys.stderr)
    os.makedirs("build", exist_ok=True)
    for name in ("id_ed25519.toml", "id_ed25519.pub.toml"):
        shutil.copy2(os.path.join(src, name), os.path.join("build", name))
    for path in glob.glob(f"repo/{TARGET}/*.pkgar") + glob.glob(f"repo/{TARGET}/*.toml"):
        os.remove(path)
    for tdir in glob.glob(f"recipes/**/target/{TARGET}", recursive=True):
        for path in glob.glob(os.path.join(tdir, "stage*")) + [
                os.path.join(tdir, "auto_deps.toml"), os.path.join(tdir, ".redox-rpi-store-key")]:
            if os.path.isdir(path):
                shutil.rmtree(path)
            elif os.path.exists(path):
                os.remove(path)


def fetch_sources(config, entries):
    """Prepare the source of every recipe about to be taken from the store.

    The cookbook takes a package as cached only if the recipe's source is
    there, at its commit, with its patches applied and source_info.toml
    saying so. build-image.sh resets or deletes a source when the recipe's
    target/ is gone or its patch set changed, and leaves the rest to the
    cookbook, which does it only when it cooks. Without this, a recipe taken
    from the store kept a bare source (the next build stopped at the drift
    check, and a later cook would have built it unpatched) or none (the
    cookbook fetched it and cooked again). So run the cookbook's own fetch
    first: a no-op for a source that is in place, a clone or reset plus the
    patches otherwise. A binary package (source.pkgar) needs no source.
    Returns the names whose package can be put back.

    The cookbook's fetch resets a source with `git reset --hard`, which
    keeps the files our patches created, so the patches can fail ("The next
    patch would create the file ..."). That left a reset, unpatched source,
    and the cookbook then cooked it as it was (#1235). So after a failed
    fetch the source and target/ are removed and the fetch runs once more on
    a fresh clone; if that fails too, the recipe is left to the cookbook
    without a source, which it clones and patches when it cooks.
    """
    need = []
    paths = {}
    for name, path, entry in entries:
        paths[name] = path
        with tarfile.open(entry) as tar:
            binary = any(m.name.lstrip("./") == "source.pkgar" for m in tar.getmembers())
        if not binary:
            need.append(name)
    ok = {name for name, _, _ in entries} - set(need)

    def fetch(name):
        return subprocess.run(["./target/release/repo", "fetch", f"--filesystem={config}",
                               "--repo-binary", name], capture_output=True, text=True,
                              env={**os.environ, "CI": "1"})

    for name in need:
        out = fetch(name)
        if out.returncode != 0:
            recipe = paths[name]
            source = os.path.join(recipe, "source")
            if not os.path.islink(source):
                print(f"pkg-store: fetch of {name} failed, its source is removed and fetched again",
                      file=sys.stderr)
                shutil.rmtree(source, ignore_errors=True)
                shutil.rmtree(os.path.join(recipe, "target"), ignore_errors=True)
                out = fetch(name)
        if out.returncode == 0:
            ok.add(name)
        else:
            print(f"pkg-store: fetch of {name} failed, left to the cookbook:\n{out.stderr[-2000:]}",
                  file=sys.stderr)
    return ok


def restore(args):
    adopt_key(args.store)
    names = cook_names(args.config)
    keys = Keys(names, load_rules(args.config))
    taken, kept, cook, wanted = [], [], [], []
    for name in names:
        key = keys.key(name)
        path = keys.paths.get(name)
        entry = os.path.join(args.store, name, f"{key}.tar")
        if key is None or path is None or name in args.skip:
            cook.append(name)
            continue
        tdir = target_dir(path)
        try:
            in_place = open(stamp_path(path)).read().strip() == key
        except OSError:
            in_place = False
        if in_place and glob.glob(os.path.join(tdir, "stage*.toml")):
            kept.append(name)
            continue
        if not os.path.isfile(entry):
            # Cooked here: until export stamps it, its target/ is not the key's.
            if os.path.exists(stamp_path(path)):
                os.remove(stamp_path(path))
            cook.append(name)
            continue
        wanted.append((name, key, path, entry))
    fetched = fetch_sources(args.config, [(n, p, e) for n, _, p, e in wanted])
    for name, key, path, entry in wanted:
        tdir = target_dir(path)
        if name not in fetched:
            if os.path.exists(stamp_path(path)):
                os.remove(stamp_path(path))
            cook.append(name)
            continue
        for old in glob.glob(os.path.join(tdir, "stage*")) + [
                os.path.join(tdir, "sysroot"), os.path.join(tdir, "source.pkgar")]:
            if os.path.isdir(old):
                shutil.rmtree(old)
            elif os.path.exists(old):
                os.remove(old)
        os.makedirs(tdir, exist_ok=True)
        with tarfile.open(entry) as tar:
            tar.extractall(tdir, filter="tar")
        now = time.time()
        for p in glob.glob(os.path.join(tdir, "stage*")) + [
                os.path.join(tdir, "auto_deps.toml"), os.path.join(tdir, "source_info.toml")]:
            if os.path.exists(p):
                os.utime(p, (now, now))
        with open(stamp_path(path), "w") as f:
            f.write(key + "\n")
        os.utime(entry, (now, now))
        try:
            with open(entry[:-4] + ".json") as f:
                meta = json.load(f)
        except (OSError, ValueError):
            meta = {}
        taken.append((name, meta.get("build_id", "unknown")))
    with open(args.log, "w") as f:
        for name, build_id in taken:
            f.write(f"{name} store {build_id}\n")
    print(f"pkg-store: {len(taken)} recipes taken from the store, {len(kept)} already in "
          f"place, {len(cook)} left to the cookbook", file=sys.stderr)
    if taken:
        print("pkg-store: taken: " + " ".join(f"{n} ({b})" for n, b in taken), file=sys.stderr)
    if cook:
        print("pkg-store: left to the cookbook (cooked, or cached in this clone): " + " ".join(cook), file=sys.stderr)


def export(args):
    if args.stamp_only:
        names = cook_names(args.config)
        keys = Keys(names, load_rules(args.config))
        for name in names:
            key, path = keys.key(name), keys.paths.get(name)
            if key and path and glob.glob(os.path.join(target_dir(path), "stage*.toml")):
                with open(stamp_path(path), "w") as f:
                    f.write(key + "\n")
        return
    os.makedirs(args.store, exist_ok=True)
    keydir = os.path.join(args.store, "build-key")
    if not os.path.isdir(keydir) and os.path.isfile("build/id_ed25519.pub.toml"):
        os.makedirs(keydir)
        for name in ("id_ed25519.toml", "id_ed25519.pub.toml"):
            shutil.copy2(os.path.join("build", name), os.path.join(keydir, name))
    with open(os.path.join(keydir, "id_ed25519.pub.toml"), "rb") as f:
        store_pub = f.read()
    with open("build/id_ed25519.pub.toml", "rb") as f:
        if f.read() != store_pub:
            print("pkg-store: this clone's build key is not the store's, nothing exported",
                  file=sys.stderr)
            return
    names = cook_names(args.config)
    keys = Keys(names, load_rules(args.config))
    added = known = 0
    now = time.time()
    for name in names:
        key, path = keys.key(name), keys.paths.get(name)
        if key is None or path is None:
            continue
        tdir = target_dir(path)
        members = [os.path.basename(p) for p in glob.glob(os.path.join(tdir, "stage*.pkgar"))
                   + glob.glob(os.path.join(tdir, "stage*.toml"))]
        if not any(m.endswith(".toml") for m in members):
            continue
        extras = ["auto_deps.toml", "source_info.toml", "source.pkgar", "sysroot"]
        if name in UNPACKED:
            extras.append("stage")
        for extra in extras:
            if os.path.exists(os.path.join(tdir, extra)):
                members.append(extra)
        entry = os.path.join(args.store, name, f"{key}.tar")
        if os.path.isfile(entry):
            os.utime(entry, (now, now))
            known += 1
        else:
            os.makedirs(os.path.dirname(entry), exist_ok=True)
            tmp = f"{entry}.{os.getpid()}.tmp"
            with tarfile.open(tmp, "w") as tar:
                for m in sorted(members):
                    tar.add(os.path.join(tdir, m), arcname=m)
            with open(entry[:-4] + ".json", "w") as f:
                json.dump({"recipe": name, "build_id": args.build_id,
                           "date": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}, f)
            os.replace(tmp, entry)
            added += 1
        with open(stamp_path(path), "w") as f:
            f.write(key + "\n")
    old = 0
    for entry in glob.glob(os.path.join(args.store, "*", "*.tar")):
        if now - os.path.getmtime(entry) > KEEP_DAYS * 86400:
            os.remove(entry)
            if os.path.exists(entry[:-4] + ".json"):
                os.remove(entry[:-4] + ".json")
            old += 1
    print(f"pkg-store: exported {added} new, {known} already in the store, {old} old entries "
          f"removed", file=sys.stderr)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("restore")
    r.add_argument("--store", required=True)
    r.add_argument("--config", required=True)
    r.add_argument("--log", required=True)
    r.add_argument("--skip", action="append", default=[],
                   help="leave this recipe to the cookbook (repeatable)")
    e = sub.add_parser("export")
    e.add_argument("--store", required=True)
    e.add_argument("--config", required=True)
    e.add_argument("--build-id", required=True)
    e.add_argument("--stamp-only", action="store_true")
    args = ap.parse_args()
    restore(args) if args.cmd == "restore" else export(args)


if __name__ == "__main__":
    main()
