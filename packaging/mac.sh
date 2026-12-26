#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
app="$PWD/Perekin.app"
test -x "$app/Contents/MacOS/perekin"
codesign --verify --strict "$app"
stage=$(mktemp -d)
mounted=0
cleanup() {
  if [[ "$mounted" == 1 ]]; then
    hdiutil detach "$stage/check" || return
  fi
  rm -rf "$stage"
}
trap cleanup EXIT
mkdir "$stage/image" "$stage/check"
ditto "$app" "$stage/image/Perekin.app"
ln -s /Applications "$stage/image/Applications"
hdiutil create -quiet -volname Perekin -srcfolder "$stage/image" -fs HFS+ -format UDZO "$stage/Perekin.dmg"
hdiutil verify "$stage/Perekin.dmg"
hdiutil attach -readonly -nobrowse -mountpoint "$stage/check" "$stage/Perekin.dmg"
mounted=1
bundle="$stage/check/Perekin.app/Contents"
test "$(plutil -extract CFBundleIconFile raw "$bundle/Info.plist")" = Perekin.icns
iconutil -c iconset "$bundle/Resources/Perekin.icns" -o "$stage/restored.iconset"
test -s "$stage/restored.iconset/icon_512x512@2x.png"
codesign --verify --strict "$stage/check/Perekin.app"
test "$(readlink "$stage/check/Applications")" = /Applications
cmp "$stage/check/Perekin.app/Contents/MacOS/perekin" "$app/Contents/MacOS/perekin"
hdiutil detach "$stage/check"
mounted=0
mv "$stage/Perekin.dmg" "$PWD/Perekin-Mac.dmg"
echo "Готово: $PWD/Perekin-Mac.dmg"
