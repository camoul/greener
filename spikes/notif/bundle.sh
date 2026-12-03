#!/usr/bin/env bash
# Construit "Greener Spike.app" autour du binaire : UNUserNotificationCenter
# refuse de fonctionner pour un exécutable nu (pas de bundle identifier).
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
APP="target/Greener Spike.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp target/release/notif-spike "$APP/Contents/MacOS/notif-spike"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID:-com.camoul.greener.spike}</string>
  <key>CFBundleName</key><string>Greener Spike</string>
  <key>CFBundleExecutable</key><string>notif-spike</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$APP"   # signature ad-hoc
echo "built: $APP"
