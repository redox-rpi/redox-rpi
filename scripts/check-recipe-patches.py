#!/usr/bin/env python3
"""Every patch an experiment recipe names is next to it (#1353).

    check-recipe-patches.py RECIPE_DIR...     # verify; exit 1 and name a gap
    check-recipe-patches.py --list RECIPE_DIR # print the named patches, one per line

build-image.sh copies an experiment's whole recipe (its recipe.toml and the
patch files beside it) into the cookbook, over the upstream recipe when there
is one, then runs this on the copied directory. A recipe lists its patches in
[source] patches, sometimes with a leading ./ (netsurf); the files sit flat in
the recipe directory, so each is checked by its basename. The list can mix an
upstream recipe's own patch (redox.patch, left by the git checkout) with the
experiment's (sshd's openssh), so the check is against the assembled directory,
not the experiment folder. Without it an earlier experiment's or a half-built
clone could cook a recipe without a patch it names, which the cookbook reports
only as a blake3 "No such file" much later.
"""
import os
import sys
import tomllib


def named(recipe_dir):
    """The patches recipe_dir/recipe.toml lists, by basename (./ stripped)."""
    with open(os.path.join(recipe_dir, "recipe.toml"), "rb") as f:
        listed = tomllib.load(f).get("source", {}).get("patches", [])
    return [os.path.basename(os.path.normpath(p)) for p in listed]


def main():
    args = sys.argv[1:]
    if args and args[0] == "--list":
        for base in named(args[1]):
            print(base)
        return
    missing = 0
    for recipe_dir in args:
        for base in named(recipe_dir):
            if not os.path.isfile(os.path.join(recipe_dir, base)):
                print(f"{recipe_dir}: recipe names patch {base}, but it is not there (#1353)",
                      file=sys.stderr)
                missing = 1
    sys.exit(missing)


if __name__ == "__main__":
    main()
