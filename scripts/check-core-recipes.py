#!/usr/bin/env python3
"""Stop a build whose core recipes lost their pin, patches or static linking.

Run by scripts/build-image.sh after it prepared the recipes and again right
before the cook. A recipe that went back to its upstream state builds
without a message, from upstream's newest commit and without our patches,
while the manifest still lists both (#1041).

    check-core-recipes.py <folder with recipes/> < list

The list has one block per recipe, fields separated by a tab:

    recipe  <name>  <commit>  static|dynamic
    patch   <name in the recipe folder>  <file it was copied from>

The recipe must have exactly this commit as `rev` and exactly these patches,
in this order and with the same contents. A static one must not set
DYNAMIC_INIT or use the cargo template, which does. Prints every difference
and exits 1 if there is one.
"""
import os
import sys
import tomllib


def read(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError:
        return None


def wanted(lines):
    recipes = []
    for line in lines:
        kind, *fields = line.rstrip("\n").split("\t")
        if kind == "recipe":
            name, rev, link = fields
            recipes.append((name, rev, link, []))
        elif kind == "patch" and recipes:
            recipes[-1][3].append(tuple(fields))
        else:
            sys.exit(f"check-core-recipes: cannot read the line {line!r}")
    return recipes


def problems(folder, rev, link, patches):
    data = read(os.path.join(folder, "recipe.toml"))
    if data is None:
        return ["no recipe.toml"]
    try:
        recipe = tomllib.loads(data.decode())
    except (UnicodeDecodeError, tomllib.TOMLDecodeError) as e:
        return [f"recipe.toml is not valid: {e}"]
    source = recipe.get("source", {})
    found = []
    if source.get("rev") != rev:
        found.append(f"commit is {source.get('rev', 'not pinned')}, not {rev}")
    have, want = source.get("patches", []), [name for name, _ in patches]
    missing = [name for name in want if name not in have]
    extra = [name for name in have if name not in want]
    found += [f"patch missing: {name}" for name in missing]
    found += [f"patch not asked for: {name}" for name in extra]
    if have != want and not missing and not extra:
        found.append("patches in another order: " + ", ".join(have))
    for name, origin in patches:
        copy = read(os.path.join(folder, name))
        if name in have and (copy is None or copy != read(origin)):
            found.append(f"patch file {name} is missing or not the same as {origin}")
    build = recipe.get("build", {})
    if link == "static" and (build.get("template") == "cargo"
                             or "DYNAMIC_INIT" in build.get("script", "").split()):
        found.append("linked dynamically, but it is in config/static-recipes.conf")
    return found


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    recipes = wanted(sys.stdin)
    if not recipes:
        sys.exit("check-core-recipes: empty list")
    bad = 0
    for name, rev, link, patches in recipes:
        folder = os.path.join(sys.argv[1], "recipes/core", name)
        for problem in problems(folder, rev, link, patches):
            print(f"recipes/core/{name}: {problem}", file=sys.stderr)
            bad += 1
    if bad:
        sys.exit("the core recipes are not what this build asks for (scripts/check-core-recipes.py, #1041)")


if __name__ == "__main__":
    main()
