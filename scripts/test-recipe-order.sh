#!/usr/bin/env bash
# Host test for build-image.sh: what one build does to the recipes must not
# change the next one (#1041). An experiment that patches a core recipe as
# an extra recipe (patches/experiments/<name>/recipes/core/<recipe>/) left
# it in upstream's state for the next build without the experiment: no pin,
# no patches, linked dynamically.
#
#   scripts/test-recipe-order.sh
#
# Works in a temporary copy of this tree with two experiments of its own,
# for ion and userutils, and runs only the recipe preparation
# (--recipes-only): nothing is cooked, and the sources and packages in
# upstream/ stay as they are. Uses upstream/redox and upstream/fdt-crate of
# this clone when they are there, and downloads them otherwise.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
W="$TMP/repo"
CORE="$W/upstream/redox/recipes/core"
fails=0

fail() { echo "FAIL $*"; fails=$((fails + 1)); }
pass() { echo "PASS $*"; }

mkdir -p "$W/upstream"
(cd "$ROOT" && git ls-files -z --cached --others --exclude-standard |
    while IFS= read -r -d '' f; do [ ! -e "$f" ] || printf '%s\0' "$f"; done |
    tar -c --null -T -) | tar -x -C "$W"
for part in redox fdt-crate; do
    [ ! -d "$ROOT/upstream/$part/.git" ] || git clone -q -c advice.detachedHead=false "$ROOT/upstream/$part" "$W/upstream/$part"
done
# The copy of the fdt crate has the commit, not our patches: apply them, as
# the first build does.
if [ -d "$W/upstream/fdt-crate" ]; then
    git -C "$W/upstream/fdt-crate" checkout -q "$(git -C "$ROOT/upstream/fdt-crate" rev-parse HEAD)"
    git -C "$W/upstream/fdt-crate" apply "$W"/patches/fdt/*.patch
fi

for pair in order-test-a:ion order-test-b:userutils; do
    dir="$W/patches/experiments/${pair%%:*}/recipes/core/${pair##*:}"
    mkdir -p "$dir"
    echo "patch of ${pair%%:*}, never applied" > "$dir/0001-order-test.patch"
done

prepare() {
    "$W/scripts/build-image.sh" --recipes-only --no-test-experiments "$@" > "$TMP/log" 2>&1 || {
        cat "$TMP/log"
        return 1
    }
}
# Every core recipe's recipe.toml and patch files.
state() {
    (cd "$CORE" && find . -maxdepth 2 \( -name recipe.toml -o -name '*.patch' \) -print0 |
        sort -z | xargs -0 sha256sum)
}
# expect <text> <wanted state> [build-image.sh options]
expect() {
    local text="$1" want="$2"
    shift 2
    if ! prepare "$@"; then
        fail "$text: build-image.sh stopped"
    elif state | diff "$want" - > "$TMP/diff"; then
        pass "$text"
    else
        fail "$text: the recipes differ"
        cat "$TMP/diff"
    fi
}

prepare
state > "$TMP/none"
for recipe in ion userutils; do
    grep -q '^rev = ' "$CORE/$recipe/recipe.toml" || fail "$recipe has no pin after the first build"
done
expect "a second build without experiments" "$TMP/none"

for pair in order-test-a:ion order-test-b:userutils; do
    exp="${pair%%:*}" recipe="${pair##*:}"
    # Stands for the package of the last build: must go when the patches
    # change, and stay when they do not.
    mkdir -p "$CORE/$recipe/target" && touch "$CORE/$recipe/target/built"
    prepare --experiment "$exp" || fail "$exp: build-image.sh stopped"
    state > "$TMP/$exp"
    if grep '^patches = ' "$CORE/$recipe/recipe.toml" | grep -q "0001-.*exp-$exp-0001-order-test.patch"; then
        pass "$recipe with $exp has our patches, then the experiment's"
    else
        fail "$recipe with $exp: $(grep '^patches = ' "$CORE/$recipe/recipe.toml" || echo 'no patches')"
    fi
    [ ! -e "$CORE/$recipe/target/built" ] || fail "$recipe: the package without $exp was kept"
    mkdir -p "$CORE/$recipe/target" && touch "$CORE/$recipe/target/built"
    expect "$exp twice" "$TMP/$exp" --experiment "$exp"
    [ -e "$CORE/$recipe/target/built" ] || fail "$recipe: built again although nothing changed"
    expect "$exp, then without it ($recipe)" "$TMP/none"
    [ ! -e "$CORE/$recipe/target/built" ] || fail "$recipe: the package with $exp was kept"
done
prepare --experiment order-test-a || fail "order-test-a: build-image.sh stopped"
expect "one experiment, then another" "$TMP/order-test-b" --experiment order-test-b
# An experiment of another branch: this tree does not have it any more.
rm -r "$W/patches/experiments/order-test-b"
expect "an experiment this tree no longer has" "$TMP/none"

# pkgutils: every image builds it from source with our patches
# (config/raspi3bp-sdcard.toml, #1500), with or without a pkg-* experiment.
pkgutils_patches() { grep -c "^patches = .*0001-pkg-a-flat-repository" "$CORE/pkgutils/recipe.toml" || true; }
[ "$(pkgutils_patches)" = 1 ] && pass "pkgutils from source with our patches in the default image" ||
    fail "pkgutils: the default image lacks our patches (#1500)"
prepare --experiment pkg-hold || fail "pkg-hold: build-image.sh stopped"
[ "$(pkgutils_patches)" = 1 ] && pass "pkgutils from source (pkg-hold) with our patches" ||
    fail "pkgutils with pkg-hold: our patches are missing"
expect "pkg-hold, then without it (pkgutils)" "$TMP/none"

# The check stops a build with a broken recipe, and says what is wrong.
list() {
    printf 'recipe\tuserutils\t%s\tstatic\n' "$(awk '$1 == "userutils" { print $2 }' "$W/config/upstream.lock")"
    for patch in "$W"/patches/userutils/*.patch; do
        printf 'patch\t%s\t%s\n' "$(basename "$patch")" "$patch"
    done
}
# stops <text> <expected words>
stops() {
    if list | python3 "$W/scripts/check-core-recipes.py" "$W/upstream/redox" > "$TMP/log" 2>&1; then
        fail "check: $1 goes through"
    elif grep -q "$2" "$TMP/log"; then
        pass "check stops $1"
    else
        fail "check: $1, but it says: $(cat "$TMP/log")"
    fi
}
toml="$CORE/userutils/recipe.toml"
cp "$toml" "$TMP/good.toml"
if list | python3 "$W/scripts/check-core-recipes.py" "$W/upstream/redox"; then
    pass "check takes a good recipe"
else
    fail "check stops a good recipe"
fi
sed -i '/^rev = /d' "$toml"; stops "a recipe without a pin" "not pinned"; cp "$TMP/good.toml" "$toml"
sed -i 's/^patches = .*/patches = []/' "$toml"; stops "a recipe without our patch" "patch missing"; cp "$TMP/good.toml" "$toml"
git -C "$W/upstream/redox" show HEAD:recipes/core/userutils/recipe.toml > "$toml"
stops "upstream's recipe" "linked dynamically"; cp "$TMP/good.toml" "$toml"
patch="$(basename "$(find "$W/patches/userutils" -name '*.patch' | sort | head -1)")"
echo >> "$CORE/userutils/$patch"; stops "a changed patch file" "not the same"

[ "$fails" = 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
