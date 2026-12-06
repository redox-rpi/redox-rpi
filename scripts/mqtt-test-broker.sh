#!/usr/bin/env bash
# MQTT test broker for Pi and QEMU rows (#857): mosquitto with no login on
# 1883, and with --tls also 8883, with --client-cert also 8884, which wants a
# client certificate (#115). A subscriber writes every message with a time
# stamp to <dir>/broker.out. Both stop after --seconds or when stopped.
#
# Usage:
#   scripts/mqtt-test-broker.sh [--tls] [--client-cert] [--addr <address>]
#                               [--seconds <n>] [--dir <dir>]
#
#   --addr      listen address; default: the host's LAN address (the source
#               address of its default route). QEMU: --addr 127.0.0.1, the
#               guest reaches it as 10.0.2.2.
#   --seconds   how long it runs (default 3600)
#   --dir       where certificates, logs and broker.out go (default
#               ~/rpi-project/scratch/mqtt-test)
#
# Test certificates are made on demand in <dir>/tls and never belong in the
# repository: a CA (ca.crt), a server certificate for the listen address,
# 127.0.0.1, 10.0.2.2 and localhost, a client certificate (client.crt, CN
# redox-rpi) and one from another CA (other.crt) that the broker refuses.
# Put the CA on the device with
#   scripts/devsh-put-file.py <host> <port> <dir>/tls/ca.crt /etc/mqtt-ca.crt
# and the client certificate as /etc/mqtt-client.crt and .key.
#
# Needs mosquitto, mosquitto_sub and openssl on the host
# (apt install mosquitto mosquitto-clients openssl).
set -euo pipefail

tls=no
client_cert=no
addr=
seconds=3600
dir="$HOME/rpi-project/scratch/mqtt-test"
while [ $# -gt 0 ]; do
    case "$1" in
        --tls) tls=yes; shift ;;
        --client-cert) tls=yes; client_cert=yes; shift ;;
        --addr) addr="$2"; shift 2 ;;
        --seconds) seconds="$2"; shift 2 ;;
        --dir) dir="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

missing=""
for tool in mosquitto mosquitto_sub openssl; do
    command -v "$tool" > /dev/null || missing="$missing $tool"
done
if [ -n "$missing" ]; then
    echo "missing on this host:$missing (apt install mosquitto mosquitto-clients openssl)" >&2
    exit 1
fi

if [ -z "$addr" ]; then
    addr="$(ip -4 route get 1.1.1.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p')"
    [ -n "$addr" ] || { echo "no LAN address found, give --addr" >&2; exit 1; }
fi

mkdir -p "$dir"
t="$dir/tls"

# The CA, and certificates signed by it, made once per folder.
make_certs() {
    mkdir -p "$t"
    (
        cd "$t"
        umask 077
        ec() { openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out "$1"; }
        if [ ! -f ca.crt ]; then
            ec ca.key
            openssl req -x509 -new -key ca.key -days 3650 -subj "/CN=redox-rpi test CA" -out ca.crt
        fi
        # The server certificate names the listen address: made again when
        # the address changes.
        if [ ! -f server.crt ] || [ "$(cat server.addr 2>/dev/null)" != "$addr" ]; then
            ec server.key
            openssl req -new -key server.key -subj "/CN=redox-rpi test broker" -out server.csr
            printf 'subjectAltName = IP:%s, IP:127.0.0.1, IP:10.0.2.2, DNS:localhost\n' "$addr" > server.cnf
            openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial \
                -days 3650 -extfile server.cnf -out server.crt
            echo "$addr" > server.addr
        fi
        if [ ! -f client.crt ]; then
            printf 'extendedKeyUsage = clientAuth\n' > client.cnf
            ec client.key
            openssl req -new -key client.key -subj /CN=redox-rpi -out client.csr
            openssl x509 -req -in client.csr -CA ca.crt -CAkey ca.key -CAcreateserial \
                -days 3650 -extfile client.cnf -out client.crt
            ec other-ca.key
            openssl req -x509 -new -key other-ca.key -days 3650 -subj "/CN=other test CA" -out other-ca.crt
            ec other.key
            openssl req -new -key other.key -subj /CN=intruder -out other.csr
            openssl x509 -req -in other.csr -CA other-ca.crt -CAkey other-ca.key \
                -CAcreateserial -days 3650 -extfile client.cnf -out other.crt
        fi
        rm -f ./*.csr
    ) 2> "$dir/openssl.log"
}

conf="$dir/mosquitto.conf"
{
    echo "per_listener_settings true"
    echo "persistence false"
    echo "log_dest file $dir/mosquitto.log"
    echo "listener 1883 $addr"
    echo "allow_anonymous true"
} > "$conf"
if [ "$tls" = yes ]; then
    make_certs
    for port in 8883 8884; do
        [ "$port" = 8884 ] && [ "$client_cert" = no ] && continue
        echo "listener $port $addr"
        echo "cafile $t/ca.crt"
        echo "certfile $t/server.crt"
        echo "keyfile $t/server.key"
        if [ "$port" = 8884 ]; then
            echo "allow_anonymous false"
            echo "require_certificate true"
            echo "use_identity_as_username true"
        else
            echo "allow_anonymous true"
        fi
    done >> "$conf"
fi

echo "broker on $addr: 1883$([ "$tls" = yes ] && echo ", 8883 (TLS)")$([ "$client_cert" = yes ] && echo ", 8884 (client certificate)"), for $seconds s"
echo "messages: $dir/broker.out"
[ "$tls" = yes ] && echo "CA for the device: $t/ca.crt"

timeout "$seconds" mosquitto -c "$conf" &
broker=$!
sleep 1
kill -0 "$broker" 2> /dev/null || { echo "mosquitto did not start, see $dir/mosquitto.log" >&2; exit 1; }
if [ "$tls" = yes ]; then
    sub=(-p 8883 --cafile "$t/ca.crt")
else
    sub=(-p 1883)
fi
timeout "$seconds" mosquitto_sub -h "$addr" "${sub[@]}" -t "#" -v -F "%I %t %p" > "$dir/broker.out" 2>&1 &
wait
