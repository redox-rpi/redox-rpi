#!/bin/bash
# Packages of v0.10.0 as a pre-release on redox-rpi/pkg. Run ONLY after the maintainer's typed yes in Release & CI.
# Usage: GH_TOKEN on stdin; pkg-prerelease.sh check|publish
set -euo pipefail
read -r GH_TOKEN; export GH_TOKEN
D=~/redox-rpi-rel/keep/pkg-v0100-exit; U=https://github.com/redox-rpi/pkg/releases/download
cd $D
echo "files $(ls | wc -l), bytes $(cat * | wc -c)"
python3 - <<'PY'
import tomllib,os
p=tomllib.load(open("repo.toml","rb"))["packages"]
f={x[:-6] for x in os.listdir(".") if x.endswith(".pkgar")}
bad=[n for n in p if n not in f or not os.path.exists(n+".toml") or tomllib.load(open(n+".toml","rb")).get("blake3")!=p[n]]
print("index",len(p),"packages",len(f),"mismatch",bad,"extra",sorted(f-set(p))); raise SystemExit(bool(bad or f-set(p)))
PY
ls | grep -i devsh && { echo "devshd in the set"; exit 1; }
curl -sfL $U/v0.9.0/id_ed25519.pub.toml | cmp - id_ed25519.pub.toml && echo "same key as v0.9.0"
gh api user --jq .login | grep -qx zehrer-xyz
gh release view v0.10.0 -R redox-rpi/pkg >/dev/null 2>&1 && { echo "v0.10.0 exists already"; exit 1; }
echo "no v0.10.0 there yet"
[ "${1:-check}" = publish ] || exit 0
gh release create v0.10.0 -R redox-rpi/pkg --prerelease --latest=false --title "v0.10.0 packages" \
  --notes "Packages for the redox-rpi v0.10.0 release candidate. Pre-release for testing: files may still change until v0.10.0 is released." *
W=$(mktemp -d); for f in *; do curl -sfL "$U/v0.10.0/$f" -o "$W/$f"; done
diff -rq . "$W" && echo "PUBLISHED: all $(ls | wc -l) files downloaded again, identical"; rm -rf "$W"
