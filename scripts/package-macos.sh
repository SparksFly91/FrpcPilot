#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 2 || $# -gt 3 || ! -x "$1" ]]; then
  echo "Usage: $0 /path/to/release/frpcpilot /path/to/output [arch]" >&2
  exit 2
fi

arch="${3:-$(uname -m)}"
if ! lipo -archs "$1" | tr ' ' '\n' | grep -qx "$arch"; then
  echo "Expected a $arch binary, got: $(lipo -archs "$1")" >&2
  exit 1
fi

repo="$(cd "$(dirname "$0")/.." && pwd)"
version="$(awk -F'"' '/^version = / { print $2; exit }' "$repo/Cargo.toml")"
mkdir -p "$2"
output="$(cd "$2" && pwd)"
staging="$(mktemp -d "$output/.frpcpilot.XXXXXX")"
trap 'rm -rf "$staging"' EXIT

image_root="$staging/image"
bundle="$image_root/FrpcPilot.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
install -m 755 "$1" "$bundle/Contents/MacOS/frpcpilot"
install -m 644 "$repo/assets/icons/icon.icns" "$bundle/Contents/Resources/icon.icns"
install -m 644 "$repo/LICENSE" "$bundle/Contents/Resources/LICENSE"

cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDisplayName</key><string>FrpcPilot</string>
  <key>CFBundleName</key><string>FrpcPilot</string>
  <key>CFBundleIdentifier</key><string>com.frpcpilot.app</string>
  <key>CFBundleExecutable</key><string>frpcpilot</string>
  <key>CFBundleIconFile</key><string>icon.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version%%-*}</string>
  <key>CFBundleVersion</key><string>${version%%-*}</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

plutil -lint "$bundle/Contents/Info.plist"
codesign --force --sign - "$bundle"
codesign --verify --strict "$bundle"

ln -s /Applications "$image_root/Applications"
cat > "$image_root/Install.txt" <<'EOF'
请在 Finder 中将 FrpcPilot.app 拖到可写的应用程序目录（例如 ~/Applications），再打开安装后的应用。

In Finder, drag FrpcPilot.app to a writable Applications folder, such as ~/Applications, then open the installed copy.
EOF

hdiutil create -volname 'Install FrpcPilot' -srcfolder "$image_root" -format UDZO "$staging/FrpcPilot.dmg"
hdiutil verify "$staging/FrpcPilot.dmg"
mv -f "$staging/FrpcPilot.dmg" "$output/FrpcPilot-macos-$arch.dmg"
