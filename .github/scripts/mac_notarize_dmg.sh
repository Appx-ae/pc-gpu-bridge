#!/bin/bash
# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# Copyright (c) 2026 walidriachy
# After `tauri build` (which notarized the app itself): sign and notarize the disk image people
# download, staple Apple's approval to it, and check that Gatekeeper accepts both.
set -euo pipefail

B=target/release/bundle
DMG=$(ls "$B"/dmg/*.dmg | head -n1)
APP="$B/macos/PC Bridge.app"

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
spctl --assess --type open --context context:primary-signature -vv "$DMG"

# The app itself: from the build folder, or (CI builds only make the .dmg) from inside the disk image.
MNT=""
if [ ! -d "$APP" ]; then
  MNT=$(mktemp -d)
  hdiutil attach -nobrowse -readonly -mountpoint "$MNT" "$DMG" >/dev/null
  APP="$MNT/PC Bridge.app"
fi
codesign --verify --deep --strict --verbose=2 "$APP"
xcrun stapler validate "$APP" || echo "(The app has no ticket of its own; the disk image's ticket covers it.)"
spctl --assess --type execute -vv "$APP"
if [ -n "$MNT" ]; then
  hdiutil detach "$MNT" >/dev/null || hdiutil detach -force "$MNT" >/dev/null || true
fi
