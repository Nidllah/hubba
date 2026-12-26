#!/bin/bash
# Signs the app with the key in $KEY (hubba-android.p12 in base64) and $KEY_PASSWORD,
# if it is the key with this fingerprint: with another one no phone would take the update.
#
#   sign.sh APP.apk signing-certificate.sha256
set -euo pipefail
apk="$1"
expected="$(cat "$2")"
tools="$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)"
key="$(mktemp)"
trap 'rm -f "$key"' EXIT
base64 -d <<< "$KEY" > "$key"
"$tools/apksigner" sign --ks "$key" --ks-type PKCS12 --ks-pass env:KEY_PASSWORD "$apk"
found="$("$tools/apksigner" verify --print-certs "$apk" | sed -n 's/.*certificate SHA-256 digest: //p' | sort -u)"
if [ "$found" != "$expected" ]; then
  echo "::error::This isn't the key of the versions before: $found"
  exit 1
fi
echo "Signed: $found"
