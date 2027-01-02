#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
if ! xcode-select -p >/dev/null 2>&1; then
  echo "Установите инструменты Apple командой xcode-select --install и повторите сборку."
  exit 1
fi
if ! command -v cargo >/dev/null; then
  echo "Установите Rust с https://rustup.rs и запустите скрипт повторно."
  exit 1
fi
export CARGO_TARGET_DIR="$PWD/target"

app="$PWD/Perekin.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
version="${PEREKIN_VERSION:-$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
if [[ "${PEREKIN_UNIVERSAL:-0}" == 1 ]]; then
  cargo test --release --locked --target "$(rustc -vV | awk '/^host:/ {print $2}')"
  for arch in aarch64 x86_64; do
    cargo build --release --locked --target "$arch-apple-darwin"
  done
  lipo -create target/{aarch64,x86_64}-apple-darwin/release/perekin -output "$app/Contents/MacOS/perekin"
  lipo "$app/Contents/MacOS/perekin" -verify_arch arm64 x86_64
else
  cargo test --release --locked
  cargo build --release --locked
  install -m 755 target/release/perekin "$app/Contents/MacOS/perekin"
fi
icons="$CARGO_TARGET_DIR/Perekin.iconset"
mkdir -p "$icons"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/mac.png --out "$icons/icon_${size}x${size}.png" >/dev/null
  sips -z "$((size*2))" "$((size*2))" assets/mac.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Perekin.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIconFile</key><string>Perekin.icns</string>
<key>CFBundleExecutable</key><string>perekin</string>
<key>CFBundleIdentifier</key><string>local.perekin.desktop</string>
<key>CFBundleName</key><string>Perekin</string>
<key>CFBundleDisplayName</key><string>Перекинь</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>Поиск вашего ПК и синхронизация буфера в локальной сети.</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify "$app"
echo "Приложение собрано в $app"
if [[ "${PEREKIN_UNIVERSAL:-0}" == 1 ]]; then
  ditto -c -k --keepParent "$app" Perekin-Mac.zip
else
  open "$app"
fi
