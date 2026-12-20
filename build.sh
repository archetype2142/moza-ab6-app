#!/bin/sh
# Builds Trim.app and installs it to ~/Applications (or $DEST). Needs Xcode's command line tools.
set -e
cd "$(dirname "$0")"
DEST="${DEST:-$HOME/Applications}"
mkdir -p build
swiftc -O -swift-version 5 -target arm64-apple-macos14 -parse-as-library \
  $(find Sources -name '*.swift') \
  -framework AppKit -framework SwiftUI -framework IOKit -framework MapKit \
  -o build/Trim
APP="build/Trim.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp build/Trim "$APP/Contents/MacOS/Trim"
cp Resources/Info.plist "$APP/Contents/Info.plist"
[ -f Resources/AppIcon.icns ] && cp Resources/AppIcon.icns "$APP/Contents/Resources/"
# a stable signature keeps macOS's Accessibility permission across rebuilds; ad-hoc if there's no identity
IDENTITY=$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/.*"\(Apple Development[^"]*\)".*/\1/p' | head -1)
if [ -n "$IDENTITY" ]; then codesign --force --sign "$IDENTITY" "$APP" >/dev/null 2>&1 || codesign --force --sign - "$APP"
else codesign --force --sign - "$APP" >/dev/null 2>&1 || true; fi
mkdir -p "$DEST"
rm -rf "$DEST/Trim.app"
cp -R "$APP" "$DEST/Trim.app"
echo "Installed: $DEST/Trim.app"
