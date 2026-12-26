#!/usr/bin/env bash
# Point bastetstudio/homebrew-tap's bastet-studio cask at the build just published to
# https://dl.screenforge.studio. Called from .github/workflows/release.yml after
# scripts/publish-dl.sh.
#
#   scripts/bump-homebrew-tap.sh v0.1.65 dir/with/files
#
# The cask URLs are already versioned (dl.screenforge.studio/v#{version}/...), so
# this only bumps the version and the two sha256 lines. Needs HOMEBREW_TAP_TOKEN: a
# fine-grained personal access token limited to bastetstudio/homebrew-tap with
# Contents: read and write (the org does not allow deploy keys).
set -euo pipefail

TAG=${1:?usage: bump-homebrew-tap.sh <tag> <dir>}
DIR=${2:?usage: bump-homebrew-tap.sh <tag> <dir>}
VER=${TAG#v}
[[ "$VER" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "tag must be vX.Y.Z, got $TAG" >&2; exit 1; }
: "${HOMEBREW_TAP_TOKEN:?HOMEBREW_TAP_TOKEN is not set}"

MAC_FILE="$DIR/bastet-studio-$VER-macos-arm64.dmg"
LINUX_FILE="$DIR/bastet-studio-$VER-linux-x86_64.tar.gz"
[ -f "$MAC_FILE" ] || { echo "missing $MAC_FILE" >&2; exit 1; }
[ -f "$LINUX_FILE" ] || { echo "missing $LINUX_FILE" >&2; exit 1; }

sha() { sha256sum "$1" | awk '{print $1}'; }
MAC=$(sha "$MAC_FILE")
LINUX=$(sha "$LINUX_FILE")

WORKDIR=$(mktemp -d)
trap 'rm -rf "$WORKDIR"' EXIT

# The token goes in a request header for this process only: not in the remote URL, not in git's
# config on disk.
export GIT_CONFIG_COUNT=1
export GIT_CONFIG_KEY_0="http.https://github.com/.extraheader"
export GIT_CONFIG_VALUE_0="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$HOMEBREW_TAP_TOKEN" | base64 | tr -d '\n')"

git clone --depth 1 https://github.com/bastetstudio/homebrew-tap.git "$WORKDIR"
CASK="$WORKDIR/Casks/bastet-studio.rb"
CUR=$(sed -nE 's/^  version "(.*)"/\1/p' "$CASK")
if [ "$VER" = "$CUR" ]; then
  echo "homebrew cask already at $VER"
  exit 0
fi

# The command line tool (also the MCP server agents use) is `bs` inside the app and the Linux
# folder; releases before Bastet Studio had it as `sf`. Link it onto the PATH as bs, with its
# earlier names: screenforge-cli, and on macOS screenforge (on Linux that is the app, which passes
# commands on). Not as sf: that is the Salesforce CLI on many machines, and Homebrew stops the
# install when the name is taken. Changed once; later bumps leave it.
if ! grep -q 'MacOS/bs"' "$CASK"; then
  perl -0pi -e 's|\n    # `sf` is also the Salesforce CLI[^\n]*||; s|\n    binary "#\{appdir\}/ScreenForge.app/Contents/MacOS/sf", target: "screenforge-cli"\n|\n    binary "#{appdir}/ScreenForge.app/Contents/MacOS/bs"\n    binary "#{appdir}/ScreenForge.app/Contents/MacOS/bs", target: "screenforge"\n    binary "#{appdir}/ScreenForge.app/Contents/MacOS/bs", target: "screenforge-cli"\n|; s|\n    binary "ScreenForge/sf", target: "screenforge-cli"\n|\n    binary "ScreenForge/bs"\n    binary "ScreenForge/bs", target: "screenforge-cli"\n|' "$CASK"
  [ "$(grep -cE '^    binary ".*/bs"' "$CASK")" = 5 ] || { echo "could not link bs in the cask" >&2; exit 1; }
fi
# Releases up to 0.1.76 had ScreenForge in the file names. Changed once; later bumps leave it.
perl -pi -e 's|/ScreenForge-#\{version\}\.dmg"|/bastet-studio-#{version}-macos-arm64.dmg"|; s|/ScreenForge-#\{version\}-linux-|/bastet-studio-#{version}-linux-|' "$CASK"
[ "$(grep -cF -e '/v#{version}/bastet-studio-#{version}-macos-arm64.dmg"' -e '/v#{version}/bastet-studio-#{version}-linux-x86_64.tar.gz"' "$CASK")" = 2 ] || { echo "unexpected download addresses in the cask" >&2; exit 1; }
perl -pi -e "s/^  version \".*\"/  version \"$VER\"/; s/(arm: +)\"[0-9a-f]{64}\"/\${1}\"$MAC\"/; s/(x86_64_linux: +)\"[0-9a-f]{64}\"/\${1}\"$LINUX\"/" "$CASK"
grep -q "version \"$VER\"" "$CASK"
grep -q "$MAC" "$CASK"
grep -q "$LINUX" "$CASK"

git -C "$WORKDIR" diff
git -C "$WORKDIR" config user.name "github-actions[bot]"
git -C "$WORKDIR" config user.email "41898282+github-actions[bot]@users.noreply.github.com"
git -C "$WORKDIR" commit -am "bastet-studio $VER"
git -C "$WORKDIR" push origin HEAD:main
echo "homebrew-tap updated to bastet-studio $VER"
