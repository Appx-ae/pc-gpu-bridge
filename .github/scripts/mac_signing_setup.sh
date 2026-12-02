#!/bin/bash
# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
# Mac build machines: put the Developer ID certificate in a keychain of its own and prepare the
# notarization key, so `tauri build` signs PC Bridge with the hardened runtime and has Apple notarize
# it. Then macOS opens it with no "can't be verified" warning. Without the secrets nothing changes:
# tauri.conf.json signs it ad-hoc as before.
set -euo pipefail

if [ -z "${APPLE_CERTIFICATE:-}" ] || [ -z "${APPLE_SIGNING_IDENTITY:-}" ] || [ -z "${APPLE_API_KEY_P8:-}" ]; then
  echo "No Apple certificate here: the Mac app gets an ad-hoc signature and isn't notarized."
  exit 0
fi

KC="$RUNNER_TEMP/signing.keychain-db"
KCPASS=$(openssl rand -hex 16)
echo "$APPLE_CERTIFICATE" | base64 --decode > "$RUNNER_TEMP/cert.p12"
curl -fsSL https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer -o "$RUNNER_TEMP/g2.cer"
security create-keychain -p "$KCPASS" "$KC"
security set-keychain-settings -lut 21600 "$KC"
security unlock-keychain -p "$KCPASS" "$KC"
security import "$RUNNER_TEMP/g2.cer" -k "$KC" || true
security import "$RUNNER_TEMP/cert.p12" -k "$KC" -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign -T /usr/bin/security
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KCPASS" "$KC" >/dev/null
# shellcheck disable=SC2046
security list-keychains -d user -s "$KC" $(security list-keychains -d user | tr -d '"')
rm -f "$RUNNER_TEMP/cert.p12"
security find-identity -v -p codesigning "$KC"

printf '%s' "$APPLE_API_KEY_P8" > "$RUNNER_TEMP/AuthKey.p8"
python3 - "$APPLE_SIGNING_IDENTITY" > "$RUNNER_TEMP/mac-signing.json" <<'PY'
import json
import sys

# Notarization needs the hardened runtime; tauri.conf.json keeps it off for ad-hoc builds.
print(json.dumps({"bundle": {"macOS": {"signingIdentity": sys.argv[1], "hardenedRuntime": True}}}))
PY
{
  echo "APPLE_API_KEY_PATH=$RUNNER_TEMP/AuthKey.p8"
  echo "MAC_SIGN_CONFIG=--config $RUNNER_TEMP/mac-signing.json"
  echo "MAC_SIGNING=1"
} >> "$GITHUB_ENV"
echo "Signing with: $APPLE_SIGNING_IDENTITY"
