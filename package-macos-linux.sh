#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
cargo build --release

OS_NAME="$(uname -s)"
if [ "$OS_NAME" = "Darwin" ]; then
    APP_DIR="dist/macos/WinShade.app"
    mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
    cp target/release/winshade "$APP_DIR/Contents/MacOS/WinShade"
    chmod +x "$APP_DIR/Contents/MacOS/WinShade"
    cp assets/WinShade.icns "$APP_DIR/Contents/Resources/WinShade.icns"
    cat > "$APP_DIR/Contents/Info.plist" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>WinShade</string>
    <key>CFBundleDisplayName</key>
    <string>WinShade 幕隐</string>
    <key>CFBundleIdentifier</key>
    <string>com.winshade.rust</string>
    <key>CFBundleVersion</key>
    <string>2.0.0</string>
    <key>CFBundleShortVersionString</key>
    <string>2.0.0</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleExecutable</key>
    <string>WinShade</string>
    <key>CFBundleIconFile</key>
    <string>WinShade.icns</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF
    echo "Packaged macOS bundle: $APP_DIR"
else
    OUT_DIR="dist/linux-x64"
    mkdir -p "$OUT_DIR"
    cp target/release/winshade "$OUT_DIR/winshade"
    chmod +x "$OUT_DIR/winshade"
    cp assets/WinShade.png "$OUT_DIR/winshade.png"
    cat > "$OUT_DIR/winshade.desktop" << 'EOF'
[Desktop Entry]
Type=Application
Name=WinShade (Rust)
Comment=Extreme-performance global screen dimmer & privacy curtain
Exec=./winshade
Icon=winshade
Terminal=false
Categories=Utility;System;Settings;
EOF
    echo "Packaged Linux bundle: $OUT_DIR"
fi
