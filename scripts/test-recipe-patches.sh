#!/usr/bin/env bash
# Host test for scripts/check-recipe-patches.py (#1353): an experiment that
# brings a whole recipe must have every patch that recipe names next to it,
# and build-image.sh must stop loudly when one is missing instead of letting
# the cook fail much later with a blake3 "No such file". This checker is what
# build-image.sh runs on the assembled recipe directory.
#
#   scripts/test-recipe-patches.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CHECK="$ROOT/scripts/check-recipe-patches.py"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
fails=0

fail() { echo "FAIL $*"; fails=$((fails + 1)); }
pass() { echo "PASS $*"; }

# A recipe.toml naming two patches: one with a leading ./ (as netsurf writes
# them), one without (as sshd's openssh does).
mk() {
    mkdir -p "$1"
    cat > "$1/recipe.toml" <<'EOF'
[source]
tar = "https://example.invalid/whole-3.11.tar.gz"
blake3 = "0000000000000000000000000000000000000000000000000000000000000000"
patches = [
    "./a.patch",
    "b.patch",
]

[build]
template = "custom"
script = "true"
EOF
}

# All named patches present: the check is happy.
d="$TMP/ok"; mk "$d"; : > "$d/a.patch"; : > "$d/b.patch"
if python3 "$CHECK" "$d" 2> "$TMP/err"; then
    pass "a recipe with all its patches present"
else
    fail "a recipe with all its patches present: $(cat "$TMP/err")"
fi

# --list prints the named patches by basename, the ./ stripped.
got="$(python3 "$CHECK" --list "$d" | sort | paste -sd, -)"
[ "$got" = "a.patch,b.patch" ] && pass "--list strips the ./ prefix" ||
    fail "--list gave: $got"

# A named patch missing: the check stops the build and names the patch.
d="$TMP/missing"; mk "$d"; : > "$d/b.patch"   # a.patch absent
if python3 "$CHECK" "$d" 2> "$TMP/err"; then
    fail "a recipe missing a named patch goes through"
elif grep -q 'a\.patch' "$TMP/err"; then
    pass "a recipe missing a named patch is stopped, and it is named"
else
    fail "missing patch, but the message does not name it: $(cat "$TMP/err")"
fi

# A recipe that names no patches is fine.
d="$TMP/none"; mkdir -p "$d"
printf '[source]\ntar = "x"\n\n[build]\ntemplate = "custom"\nscript = "true"\n' > "$d/recipe.toml"
if python3 "$CHECK" "$d" 2> "$TMP/err"; then
    pass "a recipe with no patches"
else
    fail "a recipe with no patches: $(cat "$TMP/err")"
fi

[ "$fails" = 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
