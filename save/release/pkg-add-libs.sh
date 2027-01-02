#!/bin/bash
# Adds NetSurf's five libraries to the pre-release v0.10.0 on redox-rpi/pkg. Run ONLY after the maintainer's typed yes.
# Usage: GH_TOKEN on stdin; pkg-add-libs.sh check|publish
set -euo pipefail
read -r GH_TOKEN; export GH_TOKEN
K=~/redox-rpi-rel/keep; D=$K/pkg-v0100-final; U=https://github.com/redox-rpi/pkg/releases/download/v0.10.0
new=$(cd $D; ls {expat,freetype2,libiconv,libjpeg,libpng}.{pkgar,toml}); cd $D
[ "$(diff -rq $K/pkg-v0100-exit $D | grep -vc "^Only in $D")" = 1 ] && echo "only repo.toml differs, new: $(echo $new | wc -w) files"
python3 -c 'import tomllib,os
p=tomllib.load(open("repo.toml","rb"))["packages"]; bad=[n for n in p if tomllib.load(open(n+".toml","rb"))["blake3"]!=p[n] or not os.path.exists(n+".pkgar")]
dep={d for n in p for d in tomllib.load(open(n+".toml","rb")).get("depends",[])}
print("index",len(p),"mismatch",bad,"dependencies outside the set",sorted(dep-set(p))); raise SystemExit(bool(bad))'
gh release view v0.10.0 -R redox-rpi/pkg --json isPrerelease,assets --jq '"pre-release \(.isPrerelease), assets \(.assets|length)"'
curl -sfL $U/repo.toml | cmp - $K/pkg-v0100-exit/repo.toml && echo "index online is the one we uploaded"
[ "${1:-check}" = publish ] || exit 0
gh release upload v0.10.0 -R redox-rpi/pkg $new
gh release upload v0.10.0 -R redox-rpi/pkg --clobber repo.toml
W=$(mktemp -d); ls | xargs -P 6 -I{} curl -sfL "$U/{}" -o "$W/{}"
diff -rq . "$W" && echo "PUBLISHED: all $(ls | wc -l) files downloaded again, identical"; rm -rf "$W"
