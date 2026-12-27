#!/bin/bash
# The service identifies its owner by bundle. Test only an isolated, ad-hoc
# signed bundle on the temporary hosted Mac, never the release or a user's app.
set -euo pipefail
[[ "${GITHUB_ACTIONS:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted ]]
target=$(rustc -vV | awk '/^host:/ {print $2}')
binary=$(cargo test --locked --release --target "$target" --bin perekin --no-run --message-format=json |
  jq -r 'select(.reason=="compiler-artifact" and .target.name=="perekin" and .executable!=null) | .executable')
app="$HOME/Applications/PerekinLoginTest.app"
[[ -f "$binary" && ! -e "$app" ]]
mkdir -p "$HOME/Applications"
ditto Perekin.app "$app"
plutil -replace CFBundleIdentifier -string local.perekin.test.login "$app/Contents/Info.plist"
install -m 755 "$binary" "$app/Contents/MacOS/perekin"
codesign --force --sign - "$app"
"$app/Contents/MacOS/perekin" --exact desktop::tests::hosted_login_roundtrip --ignored --nocapture
