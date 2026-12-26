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
cargo test --release --locked
cargo build --release --locked
app="$PWD/Perekin.app"
mkdir -p "$app/Contents/MacOS"
install -m 755 target/release/perekin "$app/Contents/MacOS/perekin"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>perekin</string>
<key>CFBundleIdentifier</key><string>local.perekin.desktop</string>
<key>CFBundleName</key><string>Perekin</string>
<key>CFBundleDisplayName</key><string>Перекинь</string>
<key>CFBundleShortVersionString</key><string>0.2.0</string>
<key>CFBundleVersion</key><string>2</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>Поиск вашего ПК и синхронизация буфера в локальной сети.</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify "$app"
echo "Приложение собрано в $app"
open "$app"
