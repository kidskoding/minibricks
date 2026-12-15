#!/bin/sh
# Installs the latest minibricks release:
#   curl -fsSL https://raw.githubusercontent.com/kidskoding/minibricks/master/install.sh | sh
# MINIBRICKS_INSTALL_DIR picks the directory, ~/.local/bin by default.
set -eu

repo=kidskoding/minibricks
dir=${MINIBRICKS_INSTALL_DIR:-$HOME/.local/bin}

fail() {
	echo "error: $*" >&2
	exit 1
}

case "$(uname -s)-$(uname -m)" in
Linux-x86_64 | Linux-amd64) target=x86_64-unknown-linux-gnu ;;
Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-gnu ;;
Darwin-arm64) target=aarch64-apple-darwin ;;
*) fail "there's no minibricks build for $(uname -s) on $(uname -m). See https://github.com/$repo#development to build it." ;;
esac

if command -v sha256sum >/dev/null; then
	sha256="sha256sum"
elif command -v shasum >/dev/null; then
	sha256="shasum -a 256"
else
	fail "sha256sum or shasum is needed to check the download"
fi

# /releases/latest redirects to the newest release's tag.
latest=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$repo/releases/latest")
version=${latest##*/}
case "$version" in
v*) ;;
*) fail "couldn't find a minibricks release" ;;
esac

archive="minibricks-$version-$target.tar.gz"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading minibricks $version for $target"
curl -fsSL -o "$tmp/$archive" "https://github.com/$repo/releases/download/$version/$archive"
curl -fsSL -o "$tmp/$archive.sha256" "https://github.com/$repo/releases/download/$version/$archive.sha256"
(cd "$tmp" && $sha256 -c "$archive.sha256" >/dev/null 2>&1) || fail "the download doesn't match its checksum"

tar -xzf "$tmp/$archive" -C "$tmp"
mkdir -p "$dir"
mv "$tmp/minibricks" "$dir/minibricks"
echo "Installed minibricks to $dir/minibricks"

case ":$PATH:" in
*":$dir:"*) echo "Run 'minibricks serve' to start it." ;;
*)
	echo "$dir isn't on your PATH. Add it, or run '$dir/minibricks serve' to start it."
	;;
esac
