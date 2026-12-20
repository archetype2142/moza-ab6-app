#!/bin/sh
# Builds Trim.app and installs it to ~/Applications (or $DEST). Needs Xcode's command line tools, and Rust (cargo)
# for trim-core: the app's logic lives in core/ (a static library with UniFFI's Swift bindings, module TrimCore);
# Sources/ is the screens.
#
#   DEST=build/out ./build.sh        build into build/out instead of installing
#   TRIM_CORE=0 ./build.sh           build the Swift-only app as it was before trim-core (the commit in
#                                    tools/swift-only-ref), for when core/ doesn't build
set -e
cd "$(dirname "$0")"
DEST="${DEST:-$HOME/Applications}"
TRIM_CORE="${TRIM_CORE:-1}"
mkdir -p build
SRC=Sources
RES=Resources
CORE_FLAGS=""
if [ "$TRIM_CORE" = "0" ]; then
  REF=$(cat tools/swift-only-ref)
  echo "TRIM_CORE=0: the Swift-only app from $REF"
  rm -rf build/swift-only && mkdir -p build/swift-only
  git archive "$REF" Sources Resources | tar -x -C build/swift-only
  SRC=build/swift-only/Sources
  RES=build/swift-only/Resources
else
  TARGET=aarch64-apple-darwin
  GEN=build/core
  (cd core && MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release -p trim-core --features ffi --target $TARGET) || {
    echo "trim-core didn't build. TRIM_CORE=0 ./build.sh builds the Swift-only app." >&2; exit 1; }
  LIB=core/target/$TARGET/release/libtrim_core.a
  rm -rf $GEN && mkdir -p $GEN
  (cd core && cargo run -q --release -p trim-core --features bindgen --bin uniffi-bindgen -- \
    generate --library target/$TARGET/release/libtrim_core.a --language swift --out-dir ../$GEN) 2>&1 | grep -v swiftformat || true
  # the generated Swift is its own module, so its types (Profile, Rgb, …) never clash with the screens' own
  swiftc -O -swift-version 5 -target arm64-apple-macos14 -parse-as-library -module-name TrimCore \
    -emit-module -emit-module-path $GEN/TrimCore.swiftmodule -emit-library -static -o $GEN/libTrimCoreSwift.a \
    -Xcc -fmodule-map-file=$GEN/trim_coreFFI.modulemap -I $GEN $GEN/trim_core.swift
  CORE_FLAGS="-I $GEN -Xcc -fmodule-map-file=$GEN/trim_coreFFI.modulemap $GEN/libTrimCoreSwift.a $LIB -framework CoreFoundation -framework Security"
fi
# shellcheck disable=SC2046,SC2086
swiftc -O -swift-version 5 -target arm64-apple-macos14 -parse-as-library \
  $(find $SRC -name '*.swift') $CORE_FLAGS \
  -framework AppKit -framework SwiftUI -framework IOKit -framework MapKit \
  -o build/Trim
APP="build/Trim.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp build/Trim "$APP/Contents/MacOS/Trim"
cp $RES/Info.plist "$APP/Contents/Info.plist"
[ -f $RES/AppIcon.icns ] && cp $RES/AppIcon.icns "$APP/Contents/Resources/"
# a stable signature keeps macOS's Accessibility permission across rebuilds; ad-hoc if there's no identity
IDENTITY=$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/.*"\(Apple Development[^"]*\)".*/\1/p' | head -1)
if [ -n "$IDENTITY" ]; then codesign --force --sign "$IDENTITY" "$APP" >/dev/null 2>&1 || codesign --force --sign - "$APP"
else codesign --force --sign - "$APP" >/dev/null 2>&1 || true; fi
mkdir -p "$DEST"
rm -rf "$DEST/Trim.app"
cp -R "$APP" "$DEST/Trim.app"
echo "Installed: $DEST/Trim.app"
