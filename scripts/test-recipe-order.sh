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

# #1610: a recipe whose tarball source changed after a pin bump. Cook keeps an
# earlier build's source.tar, so the new recipe's patches fail against the old
# version (gettext 0.22.5 vs 1.0). build-image.sh drops the stale download when
# the recipe asks for a different tar/blake3, and leaves it when it does not.
# tbtest-1610 is an untracked recipe outside recipes/core, so the core checks
# ignore it and the plain prepare above leaves the tree as it is.
tb="$W/upstream/redox/recipes/tools/tbtest-1610"
mkdir -p "$tb/source" "$tb/target"
printf '[source]\ntar = "https://example.invalid/tbtest-1.0.tar.gz"\nblake3 = "aaaa"\n[build]\ntemplate = "custom"\n' > "$tb/recipe.toml"
: > "$tb/source.tar"; touch "$tb/source/f" "$tb/target/built"
prepare || fail "#1610: build-image.sh stopped (first build)"
if [ -e "$tb/source.tar" ] && [ -e "$tb/target/built" ] && [ -f "$tb/.redox-rpi-source" ]; then
    pass "#1610: a first build records the tarball and keeps the source"
else
    fail "#1610: a first build dropped the source or wrote no stamp"
fi
prepare || fail "#1610: build-image.sh stopped (unchanged)"
if [ -e "$tb/source.tar" ] && [ -e "$tb/target/built" ]; then
    pass "#1610: an unchanged tarball keeps the source"
else
    fail "#1610: an unchanged tarball was dropped"
fi
sed -i 's/^blake3 = .*/blake3 = "bbbb"/' "$tb/recipe.toml"
prepare || fail "#1610: build-image.sh stopped (changed tarball)"
if [ ! -e "$tb/source.tar" ] && [ ! -e "$tb/source" ] && [ ! -e "$tb/target" ]; then
    pass "#1610: a changed tarball drops the stale download, tree and build"
else
    fail "#1610: a changed tarball was not dropped"
fi
rm -rf "$tb"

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

# #1597: the first build in a clone after an upstream pin change, when an
# earlier build used an experiment that patched a recipe.toml outside
# recipes/core (games/freedoom, tests/relibc-tests-bins, ...). That
# recipe.toml is reset only after the pin checkout, which without the fix
# stops on it: "local changes would be overwritten by checkout". Needs the
# redox clone (built above if absent).
if [ -d "$W/upstream/redox/.git" ]; then
    redox="$W/upstream/redox"
    gc() { git -C "$redox" -c user.email=t@example.invalid -c user.name=test -c commit.gpgsign=false "$@"; }
    real_redox="$(awk '$1 == "redox" { print $2 }' "$W/config/upstream.lock")"
    # A clean tracked tree, then an upstream recipe outside core at the old
    # pin and a new pin that changes it, as a real bump does. origin must
    # resolve both revs, so point it at the clone itself (the build fetches
    # origin <rev>).
    git -C "$redox" checkout -q -- .
    git -C "$redox" remote set-url origin "$redox" 2>/dev/null || git -C "$redox" remote add origin "$redox"
    mkdir -p "$redox/recipes/apps/pingame"
    printf '[source]\ngit = "https://example.invalid/pingame.git"\n[build]\ntemplate = "custom"\n' > "$redox/recipes/apps/pingame/recipe.toml"
    gc add recipes/apps/pingame
    gc commit -q -m "test #1597: upstream pingame (old pin)"
    oldrev="$(git -C "$redox" rev-parse HEAD)"
    printf '[source]\ngit = "https://example.invalid/pingame.git"\nrev = "beef"\n[build]\ntemplate = "custom"\n' > "$redox/recipes/apps/pingame/recipe.toml"
    gc commit -q -m "test #1597: new pin, pingame changed upstream" -- recipes/apps/pingame/recipe.toml
    newrev="$(git -C "$redox" rev-parse HEAD)"
    gc checkout -q "$oldrev"
    # An experiment that patches that upstream recipe (a patch file and no
    # recipe.toml of its own, so build-image appends patches = [...] to the
    # tracked recipe.toml in place).
    expc="$W/patches/experiments/order-test-c/recipes/apps/pingame"
    mkdir -p "$expc"
    echo "pingame patch, never applied" > "$expc/0001-pin-reset.patch"
    sed -i "s|^redox[[:space:]].*|redox $oldrev|" "$W/config/upstream.lock"
    if prepare --experiment order-test-c &&
        grep -qxF apps/pingame "$redox/.redox-rpi-recipes" &&
        ! git -C "$redox" diff --quiet -- recipes/apps/pingame/recipe.toml; then
        pass "#1597: the experiment patched the recipe in place"
    else
        fail "#1597: the experiment did not patch the tracked recipe.toml"
    fi
    # The pin changes: the next build must put the recipe.toml back before the
    # checkout, not stop on it.
    sed -i "s|^redox[[:space:]].*|redox $newrev|" "$W/config/upstream.lock"
    if prepare --experiment order-test-c; then
        pass "#1597: a pin change after an experiment build goes through"
    else
        fail "#1597: a pin change stops on the experiment-patched recipe.toml"
    fi
    [ "$(git -C "$redox" rev-parse HEAD)" = "$newrev" ] || fail "#1597: not at the new pin afterwards"
    sed -i "s|^redox[[:space:]].*|redox $real_redox|" "$W/config/upstream.lock"
fi

[ "$fails" = 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
