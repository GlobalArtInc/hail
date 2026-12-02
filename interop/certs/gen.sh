#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="${INTEROP_GENERATED_DIR:-$(cd "$here/.." && pwd)/.generated}"
hosts=(asterisk freeswitch kamailio sipp)
renew_before=$((7 * 24 * 3600))

valid() {
    local margin="$1" host
    [ -f "$out/ca.pem" ] && [ -f "$out/ca.key" ] || return 1
    openssl x509 -in "$out/ca.pem" -noout -checkend "$margin" >/dev/null || return 1
    for host in "${hosts[@]}"; do
        [ -f "$out/$host/cert.pem" ] && [ -f "$out/$host/key.pem" ] && [ -f "$out/$host/agent.pem" ] || return 1
        openssl x509 -in "$out/$host/cert.pem" -noout -checkend "$margin" >/dev/null || return 1
    done
}

case "${1:-}" in
    --check)
        valid 0
        exit $?
        ;;
    --force) ;;
    "")
        if valid "$renew_before"; then
            echo "certificates in $out are current"
            exit 0
        fi
        ;;
    *)
        echo "usage: gen.sh [--force|--check]" >&2
        exit 2
        ;;
esac

rm -rf "$out"
mkdir -p "$out"
umask 077

printf '[req]\ndistinguished_name=dn\nprompt=no\nx509_extensions=v3_ca\n[dn]\nO=Hail interop lab\nCN=Hail interop lab CA\n[v3_ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n' >"$out/ca.cnf"

openssl genrsa -out "$out/ca.key" 2048 2>/dev/null
openssl req -x509 -new -config "$out/ca.cnf" -key "$out/ca.key" -sha256 -days 365 -out "$out/ca.pem"
rm -f "$out/ca.cnf"

for host in "${hosts[@]}"; do
    dir="$out/$host"
    mkdir -p "$dir"
    openssl genrsa -out "$dir/key.pem" 2048 2>/dev/null
    openssl req -new -key "$dir/key.pem" -subj "/O=Hail interop lab/CN=$host.lab" -out "$dir/req.csr"
    printf 'subjectAltName=DNS:%s.lab,DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth,clientAuth\n' "$host" >"$dir/ext.cnf"
    openssl x509 -req -in "$dir/req.csr" -CA "$out/ca.pem" -CAkey "$out/ca.key" \
        -CAserial "$out/ca.srl" -CAcreateserial \
        -sha256 -days 365 -extfile "$dir/ext.cnf" -out "$dir/cert.pem" 2>/dev/null
    cat "$dir/key.pem" "$dir/cert.pem" >"$dir/agent.pem"
    cp "$out/ca.pem" "$dir/ca.pem"
    cp "$out/ca.pem" "$dir/cafile.pem"
    rm -f "$dir/req.csr" "$dir/ext.cnf"
    chmod 600 "$dir/key.pem" "$dir/agent.pem"
    chmod 644 "$dir/cert.pem" "$dir/ca.pem" "$dir/cafile.pem"
done

rm -f "$out/ca.srl"
chmod 644 "$out/ca.pem"
chmod 600 "$out/ca.key"
echo "certificates written to $out"
