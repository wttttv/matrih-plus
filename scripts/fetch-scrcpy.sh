#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

version=3.1
asset="scrcpy-server-v$version"
server="src-tauri/resources/$asset"
sha256=958f0944a62f23b1f33a16e9eb14844c1a04b882ca175a738c16d23cb22b86c0

verify() {
    printf '%s  %s\n' "$sha256" "$1" | shasum -a 256 -c -
}

if [ -f "$server" ] && verify "$server" >/dev/null 2>&1; then
    exit 0
fi

download=$(mktemp "$server.XXXXXXXX")
trap 'rm -f "$download"' EXIT
curl --fail --location --silent --show-error --retry 2 \
    "https://github.com/Genymobile/scrcpy/releases/download/v$version/$asset" \
    --output "$download"
verify "$download"
chmod 0644 "$download"
mv -f "$download" "$server"
