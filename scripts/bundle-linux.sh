#!/usr/bin/env bash
# Linux packages: target/bastet-studio-<version>-linux-x86_64.tar.gz (portable folder) and
# target/bastet-studio_<version>_amd64.deb (installs to /opt/screenforge with a `screenforge`
# command, desktop entry and icon). Both carry a static ffmpeg + ffprobe next to the executable
# (scripts/fetch-ffmpeg.sh picks a build that includes the X11 grabber), so neither needs the
# distro's ffmpeg.
#
#   scripts/bundle-linux.sh            # release build + both packages
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION=$(grep -m1 '^version = ' Cargo.toml | sed -E 's/version = "(.*)"/\1/')
ARCH_DEB=amd64; ARCH=x86_64
cargo build --release -p studio -p sf-cli
BIN=target/release/screenforge

# portable folder: <dir>/screenforge + assets/ (the app finds assets next to its executable)
DIR=target/linux/ScreenForge
rm -rf target/linux && mkdir -p "$DIR"
cp "$BIN" "$DIR/screenforge" && strip "$DIR/screenforge" || true
# the command line tool and MCP server for agents (`bs mcp`). `sf` is its earlier name,
# which agents set up before still start; it stays off the PATH, where it is the Salesforce CLI on
# many machines. `screenforge` opens the app, and passes commands (`screenforge mcp`) on to bs.
cp target/release/bs "$DIR/bs" && strip "$DIR/bs" || true
ln -s bs "$DIR/sf"
FFDIR=$(./scripts/fetch-ffmpeg.sh)
cp "$FFDIR/ffmpeg" "$FFDIR/ffprobe" "$DIR/"
cp "$FFDIR/LICENSE.txt" "$DIR/FFMPEG-LICENSE.txt"
cp -R assets "$DIR/assets"
# Kokoro (the on-device narration voice): fetched to where .cargo/config.toml says, checksummed
KOKORO=$(cargo run --release -p sf-tts --bin fetch-kokoro)
cp -R "$KOKORO" "$DIR/kokoro-v1.0"
cp apps/studio/assets/icon-256.png "$DIR/screenforge.png"
cat > "$DIR/screenforge.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=Bastet Studio
Comment=Screen recorder and timeline editor
Exec=screenforge %F
Icon=screenforge
Terminal=false
Categories=AudioVideo;Video;Recorder;
MimeType=inode/directory;
StartupWMClass=screenforge
DESK
cat > "$DIR/README.txt" <<TXT
Bastet Studio $VERSION for Linux (x86_64)

Run ./screenforge. ./bs is the command line tool; `./bs mcp` is the MCP server that lets
your own agent (Claude Code, Codex …) record and edit. ffmpeg and ffprobe are included (static GPL builds from
https://github.com/BtbN/FFmpeg-Builds; see FFMPEG-LICENSE.txt).
Recording works in X11 sessions; Wayland recording is not supported yet. Pick an "on Xorg"
session at the login screen; GNOME 49 and later have none, so install an X11 desktop such as
Xfce (sudo apt install xfce4 xserver-xorg) and log in to "Xfce Session".
Editing and exporting existing projects work everywhere.
TXT
TAR="target/bastet-studio-$VERSION-linux-$ARCH.tar.gz"
tar -C target/linux -czf "$TAR" ScreenForge

# .deb
ROOT=target/linux/deb
mkdir -p "$ROOT/DEBIAN" "$ROOT/opt" "$ROOT/usr/bin" "$ROOT/usr/share/applications" "$ROOT/usr/share/icons/hicolor/256x256/apps"
cp -R "$DIR" "$ROOT/opt/screenforge"
rm -f "$ROOT/opt/screenforge/README.txt"
ln -s /opt/screenforge/screenforge "$ROOT/usr/bin/screenforge"
ln -s /opt/screenforge/bs "$ROOT/usr/bin/bs"
ln -s /opt/screenforge/bs "$ROOT/usr/bin/screenforge-cli"
mv "$ROOT/opt/screenforge/screenforge.desktop" "$ROOT/usr/share/applications/screenforge.desktop"
mv "$ROOT/opt/screenforge/screenforge.png" "$ROOT/usr/share/icons/hicolor/256x256/apps/screenforge.png"
SIZE=$(du -sk "$ROOT" | cut -f1)
cat > "$ROOT/DEBIAN/control" <<CTRL
Package: screenforge
Version: $VERSION
Section: video
Priority: optional
Architecture: $ARCH_DEB
Installed-Size: $SIZE
Depends: libc6 (>= 2.39), libgtk-3-0 | libgtk-3-0t64, libasound2 | libasound2t64, libxtst6, libxkbcommon0, libx11-6, libxcursor1, libxrandr2, libxi6, libpipewire-0.3-0 | libpipewire-0.3-0t64
Maintainer: Mehfuz Hossain <mehfuz@smartloop.ai>
Homepage: https://bastet.studio
Description: Screen recorder and timeline editor
 Record the screen and edit on a timeline: automatic zooms, smooth cursor,
 backgrounds, music and a separate audio track. Projects are saved as
 .screenforge packages; Screen Studio projects can be imported.
CTRL
DEB="target/bastet-studio_${VERSION}_${ARCH_DEB}.deb"
dpkg-deb -Zxz --root-owner-group --build "$ROOT" "$DEB" >/dev/null
# fixed names: the app's updater and dl.screenforge.studio/latest/ look for exactly these
cp "$TAR" target/ScreenForge-linux-x86_64.tar.gz
cp "$DEB" target/screenforge_amd64.deb
echo "$TAR"
echo "$DEB"
