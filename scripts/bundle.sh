#!/bin/sh
# Assemble a macOS app bundle at target/ScreenForge.app (debug by default, `--release` for release).
set -e
cd "$(dirname "$0")/.."
PROFILE=debug
if [ "$1" = "--release" ]; then PROFILE=release; cargo build --release -p studio -p sf-cli; else cargo build -p studio -p sf-cli; fi
APP=target/ScreenForge.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "target/$PROFILE/screenforge" "$APP/Contents/MacOS/ScreenForge"
# the command line tool, also the MCP server agents use:
#   claude mcp add screenforge -- /Applications/ScreenForge.app/Contents/MacOS/bs mcp
cp "target/$PROFILE/bs" "$APP/Contents/MacOS/bs"
# its name before Bastet Studio, which agents set up earlier still start
ln -s bs "$APP/Contents/MacOS/sf"
cp apps/studio/assets/icon.icns "$APP/Contents/Resources/icon.icns"
# Bastet Studio's own wallpapers (and any other bundled assets) → Contents/Resources/assets
mkdir -p "$APP/Contents/Resources/assets" && cp -R assets/. "$APP/Contents/Resources/assets/"
# ffmpeg: bundle self-contained static binaries (Homebrew's link to /opt/homebrew dylibs, which
# the hardened runtime rejects and which users do not have). scripts/fetch-ffmpeg.sh caches them.
FFDIR=$(./scripts/fetch-ffmpeg.sh)
mkdir -p "$APP/Contents/Resources/bin"
cp "$FFDIR/ffmpeg" "$APP/Contents/Resources/bin/ffmpeg"
cp "$FFDIR/ffprobe" "$APP/Contents/Resources/bin/ffprobe"
# Kokoro (the on-device narration voice): fetched to where .cargo/config.toml says, checksummed
RELEASE_FLAG=; [ "$PROFILE" = release ] && RELEASE_FLAG=--release
KOKORO=$(cargo run $RELEASE_FLAG -p sf-tts --bin fetch-kokoro)
cp -R "$KOKORO" "$APP/Contents/Resources/kokoro-v1.0"
VERSION=$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)".*/\1/')
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Bastet Studio</string>
  <key>CFBundleDisplayName</key><string>ScreenForge</string>
  <key>LSHasLocalizedDisplayName</key><true/>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleIdentifier</key><string>dev.screenforge.app</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleExecutable</key><string>ScreenForge</string>
  <key>CFBundleIconFile</key><string>icon.icns</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.video</string>
  <key>NSMicrophoneUsageDescription</key><string>Bastet Studio records your microphone when you choose to.</string>
  <key>NSCameraUsageDescription</key><string>Bastet Studio records your camera when you choose to.</string>
  <key>NSAudioCaptureUsageDescription</key><string>Bastet Studio records system audio when you choose to.</string>
  <key>UTExportedTypeDeclarations</key><array><dict>
    <key>UTTypeIdentifier</key><string>dev.screenforge.project</string>
    <key>UTTypeDescription</key><string>Bastet Studio Project</string>
    <key>UTTypeConformsTo</key><array><string>com.apple.package</string><string>public.composite-content</string></array>
    <key>UTTypeIconFile</key><string>icon.icns</string>
    <key>UTTypeTagSpecification</key><dict><key>public.filename-extension</key><array><string>screenforge</string></array></dict>
  </dict><dict>
    <key>UTTypeIdentifier</key><string>dev.screenforge.preset</string>
    <key>UTTypeDescription</key><string>Bastet Studio Preset</string>
    <key>UTTypeConformsTo</key><array><string>com.apple.package</string></array>
    <key>UTTypeTagSpecification</key><dict><key>public.filename-extension</key><array><string>screenforgepreset</string></array></dict>
  </dict></array>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>Bastet Studio Project</string>
    <key>LSItemContentTypes</key><array><string>dev.screenforge.project</string></array>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>LSHandlerRank</key><string>Owner</string>
    <key>LSTypeIsPackage</key><true/>
  </dict><dict>
    <key>CFBundleTypeName</key><string>Screen Studio Project (import)</string>
    <key>CFBundleTypeExtensions</key><array><string>screenstudio</string></array>
    <key>CFBundleTypeRole</key><string>Viewer</string>
    <key>LSHandlerRank</key><string>Alternate</string>
    <key>LSTypeIsPackage</key><true/>
  </dict></array>
</dict></plist>
PLIST
# The Dock, Finder and Spotlight go by the file name, which stays ScreenForge.app because installed
# copies look for it when they update. They show this name instead, but only while
# CFBundleDisplayName above is the same as the file name.
mkdir -p "$APP/Contents/Resources/en.lproj"
cat > "$APP/Contents/Resources/en.lproj/InfoPlist.strings" <<STRINGS
CFBundleName = "Bastet Studio";
CFBundleDisplayName = "Bastet Studio";
STRINGS
# Code signing. macOS privacy permissions (Screen Recording, Input Monitoring, Microphone) are
# tied to the app's signature: an ad-hoc signed build gets a new identity on every rebuild and is
# asked again each time. Use a Developer ID from the keychain when available (CI passes
# CODESIGN_IDENTITY explicitly); otherwise sign ad-hoc with a stable identifier.
ENT=apps/studio/assets/entitlements.plist
if [ -z "$CODESIGN_IDENTITY" ] && [ "$NO_SIGN" != "1" ]; then
  CODESIGN_IDENTITY=$(security find-identity -v -p codesigning 2>/dev/null | grep "Developer ID Application" | head -1 | sed -E 's/.*"(.*)".*/\1/')
fi
if [ -n "$CODESIGN_IDENTITY" ]; then
  for f in "$APP/Contents/Resources/bin/"* "$APP/Contents/MacOS/bs"; do [ -f "$f" ] && codesign --force --options runtime --timestamp --entitlements "$ENT" --sign "$CODESIGN_IDENTITY" "$f"; done
  codesign --force --options runtime --timestamp --entitlements "$ENT" --identifier dev.screenforge.app --sign "$CODESIGN_IDENTITY" "$APP"
  codesign --verify --deep --strict --verbose=2 "$APP"
  echo "signed as $CODESIGN_IDENTITY"
else
  codesign --force --sign - "$APP/Contents/MacOS/bs"
  codesign --force --identifier dev.screenforge.app --sign - "$APP"
  echo "signed ad-hoc (permissions reset on every rebuild; add a Developer ID certificate to avoid that)"
fi
echo "built $APP"
