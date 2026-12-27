#!/usr/bin/env bash
# Puts wgpu 28 with Redox in its platform lists into crates/, where the
# [patch.crates-io] lines of Cargo.toml look for it. The recipe runs this;
# run it by hand before calling cargo in this directory.
set -euo pipefail
cd "$(dirname "$0")"
rm -rf crates
mkdir crates
while read -r name version sum; do
    file="crates/$name.crate"
    curl -sSfL --retry 3 -o "$file" "https://static.crates.io/crates/$name/$name-$version.crate"
    echo "$sum  $file" | shasum -a 256 -c - > /dev/null
    tar -xzf "$file" -C crates
    mv "crates/$name-$version" "crates/$name"
    rm "$file"
done << 'END'
wgpu 28.0.0 f9cb534d5ffd109c7d1135f34cdae29e60eab94855a625dcfe1705f8bc7ad79f
wgpu-core 28.0.1 d23f4642f53f666adcfd2d3218ab174d1e6681101aef18696b90cbe64d1c10f9
wgpu-core-deps-windows-linux-android 28.0.0 68ca976e72b2c9964eb243e281f6ce7f14a514e409920920dcda12ae40febaae
END
patch -s -d crates -p1 < wgpu-28-redox.patch
