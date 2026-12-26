#!/bin/sh
# Makes the key that every version of the app is signed with. Once: see Publishing in
# README.md. Works in Git Bash on Windows too.
#
#   new-key.sh FOLDER      (outside the repository)
set -eu
export MSYS_NO_PATHCONV=1
folder="${1:?new-key.sh FOLDER}"
if [ -e "$folder/hubba-android.p12" ]; then
  echo "There is a key in $folder already." >&2
  exit 1
fi
umask 077
mkdir -p "$folder"
cd "$folder"
# (Good for 100 years: Android never lets an app change to another one by itself.)
openssl req -x509 -newkey rsa:4096 -sha256 -days 36500 -nodes \
  -subj "/CN=hubba for Android" -keyout key.pem -out certificate.pem 2> /dev/null
openssl rand -hex 24 > password.txt
openssl pkcs12 -export -name hubba -inkey key.pem -in certificate.pem \
  -passout file:password.txt -out hubba-android.p12
rm key.pem
openssl x509 -in certificate.pem -outform DER | openssl dgst -sha256 -r | cut -d' ' -f1 \
  > signing-certificate.sha256
rm certificate.pem
echo "signing-certificate.sha256 (not secret): $(cat signing-certificate.sha256)"
