#!/usr/bin/env bash
# Checks tools/sbc against Google's libsbc (Apache-2.0), used here only as a
# test oracle and never linked into tools/sbc (#1497 step 6). For every
# rate, channel mode, allocation method, subband and block count:
#   - libsbc decodes every frame of our stream without an error (header and
#     CRC), so our bit allocation and frame layout match its own;
#   - our frames have the same header bytes and size as libsbc's encoder
#     gives for the same settings;
#   - the SNR of our stream, decoded by libsbc, is at most 1 dB below the
#     SNR of libsbc's own encoder.
# Needs git, a C compiler, make and cargo. Exit status 0 when all pass.
set -euo pipefail

LIBSBC_REV=6e505650145c9973d08a0bdd5e5f5e1914305e40 # google/libsbc main, 2024
HERE="$(cd "$(dirname "$0")" && pwd)"
W="$(mktemp -d)"
trap 'rm -rf "$W"' EXIT

git clone -q https://github.com/google/libsbc.git "$W/libsbc"
git -C "$W/libsbc" checkout -q "$LIBSBC_REV"
make -s -C "$W/libsbc" >/dev/null 2>&1
make -s -C "$W/libsbc" tools >/dev/null 2>&1
cc -O2 -I "$W/libsbc/include" "$HERE/libsbc-decode.c" "$W/libsbc/bin/libsbc.a" -o "$W/decode"
(cd "$HERE/../sbc" && cargo build -q --release)
(cd "$HERE" && cargo build -q --release)
ENC="$HERE/../sbc/target/release/sbc-encode"
CHK="$HERE/target/release/sbc-check"
ESBC="$W/libsbc/bin/esbc"

fail=0 n=0
printf '%-6s %-6s %-8s %2s %2s %3s  %8s %8s\n' rate mode alloc sb bk bp ours libsbc
for rate in 16000 32000 44100 48000; do
    "$CHK" gen "$W/in1.wav" $rate 1 2
    "$CHK" gen "$W/in2.wav" $rate 2 2
    for mode in mono dual stereo joint; do
        case $mode in
            mono) in="$W/in1.wav" eopt="" ;;
            dual) in="$W/in2.wav" eopt="-d" ;;
            stereo) in="$W/in2.wav" eopt="" ;;
            joint) in="$W/in2.wav" eopt="-j" ;;
        esac
        for alloc in loudness snr; do
            aopt=""; [ $alloc = snr ] && aopt="-S"
            for sb in 4 8; do
                for bk in 4 8 12 16; do
                    case $mode in
                        mono | dual) bp=$((sb == 8 ? 31 : 15)) ;;
                        *) bp=$((sb == 8 ? 53 : 26)) ;;
                    esac
                    n=$((n + 1))
                    "$ENC" -m $mode -s $sb -B $bk -b $bp $aopt "$in" "$W/ours.sbc"
                    # shellcheck disable=SC2086
                    "$ESBC" $eopt -s $sb -B $bk -b $bp $aopt "$in" "$W/ref.sbc" 2>/dev/null
                    bad=""
                    "$W/decode" "$W/ours.sbc" "$W/ours.wav" >/dev/null || bad="$bad rejected"
                    "$W/decode" "$W/ref.sbc" "$W/ref.wav" >/dev/null || bad="$bad libsbc-rejected"
                    [ "$(head -c 3 "$W/ours.sbc" | od -An -tx1)" = "$(head -c 3 "$W/ref.sbc" | od -An -tx1)" ] || bad="$bad header"
                    [ "$(wc -c < "$W/ours.sbc")" = "$(wc -c < "$W/ref.sbc")" ] || bad="$bad size"
                    ours=$("$CHK" snr "$in" "$W/ours.wav" | cut -d' ' -f1)
                    ref=$("$CHK" snr "$in" "$W/ref.wav" | cut -d' ' -f1)
                    awk -v o="$ours" -v r="$ref" 'BEGIN { exit !(o >= r - 1.0) }' || bad="$bad snr"
                    printf '%-6s %-6s %-8s %2s %2s %3s  %8s %8s %s\n' $rate $mode $alloc $sb $bk $bp "$ours" "$ref" "${bad:-ok}"
                    [ -z "$bad" ] || fail=$((fail + 1))
                done
            done
        done
    done
done
echo "$n settings, $fail failed"
[ $fail -eq 0 ]
