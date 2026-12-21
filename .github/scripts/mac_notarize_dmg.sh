#!/bin/bash
# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
# After `tauri build` (which had Apple check the app itself): sign the disk image people download,
# have Apple check it too, and attach Apple's approval so it also counts without internet.
set -euo pipefail

DMG=$(ls target/release/bundle/dmg/*.dmg | head -n1)
codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$DMG"
out=$(xcrun notarytool submit "$DMG" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" \
      --issuer "$APPLE_API_ISSUER" --wait --timeout 30m 2>&1) || true
echo "$out"
if ! echo "$out" | grep -q "status: Accepted"; then
  id=$(echo "$out" | sed -n 's/^ *id: //p' | head -n1)
  if [ -n "$id" ]; then
    xcrun notarytool log "$id" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" || true
  fi
  echo "::error::Apple did not accept the disk image (see above)."
  exit 1
fi
xcrun stapler staple "$DMG"
xcrun stapler validate "$DMG"
verdict=$(spctl --assess --type open --context context:primary-signature -vv "$DMG" 2>&1 || true)
echo "$verdict"
if [[ "$verdict" != *"source=Notarized Developer ID"* ]]; then
  echo "::error::macOS would still warn about the disk image."
  exit 1
fi
