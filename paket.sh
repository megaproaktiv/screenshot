#!/bin/sh
# Builds the downloads into dist/:
#   Screenshot.app                        macOS, one program for Apple chips and Intel, ad-hoc signed
#   Screenshot-<version>-macos.zip        the same, zipped
#   Screenshot-<version>-windows-x64.zip  Screenshot.exe, if the MinGW cross compiler is installed
#
# sh paket.sh            both (macOS needs a Mac)
# sh paket.sh macos      only macOS
# sh paket.sh windows    only Windows (works on macOS and Linux with MinGW)
set -e
cd "$(dirname "$0")"
what=${1:-all}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p dist

if [ "$what" = all ] || [ "$what" = macos ]; then
  cargo build --release --target aarch64-apple-darwin
  cargo build --release --target x86_64-apple-darwin
  cargo test --release export_matches_the_editor >/dev/null # also draws shots/icon.png
  app=dist/Screenshot.app/Contents
  set=dist/icon.iconset
  mkdir -p "$app/MacOS" "$app/Resources" "$set"
  for s in 16 32 128 256; do
    sips -z $s $s shots/icon.png --out "$set/icon_${s}x${s}.png" >/dev/null
    sips -z $((s * 2)) $((s * 2)) shots/icon.png --out "$set/icon_${s}x${s}@2x.png" >/dev/null
  done
  iconutil -c icns "$set" -o "$app/Resources/icon.icns"
  lipo -create -output "$app/MacOS/Screenshot" \
    target/aarch64-apple-darwin/release/Screenshot target/x86_64-apple-darwin/release/Screenshot
  cat > "$app/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Screenshot</string>
<key>CFBundleDisplayName</key><string>Screenshot</string>
<key>CFBundleIdentifier</key><string>local.screenshot</string>
<key>CFBundleExecutable</key><string>Screenshot</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleDevelopmentRegion</key><string>de</string>
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
  codesign --force --sign - dist/Screenshot.app
  rm -f "dist/Screenshot-$version-macos.zip"
  ditto -c -k --keepParent dist/Screenshot.app "dist/Screenshot-$version-macos.zip"
fi

if [ "$what" = all ] || [ "$what" = windows ]; then
  # Needs: rustup target add x86_64-pc-windows-gnu, and MinGW
  # (macOS: brew install mingw-w64; Ubuntu: apt install gcc-mingw-w64-x86-64).
  if command -v x86_64-w64-mingw32-gcc >/dev/null; then
    cargo build --release --target x86_64-pc-windows-gnu
    rm -f "dist/Screenshot-$version-windows-x64.zip"
    (cd target/x86_64-pc-windows-gnu/release && zip -q -9 "../../../dist/Screenshot-$version-windows-x64.zip" Screenshot.exe)
  elif [ "$what" = windows ]; then
    echo "x86_64-w64-mingw32-gcc not found" >&2
    exit 1
  else
    echo "Windows skipped: x86_64-w64-mingw32-gcc not found" >&2
  fi
fi
ls -l dist/*.zip
