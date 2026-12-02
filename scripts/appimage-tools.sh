#!/usr/bin/env bash
# Fetch the tools Tauri's AppImage bundler runs, check each against a SHA-256
# pinned here, and put them in the directory the bundler looks in first.
#
#   scripts/appimage-tools.sh <cache-dir> [arch]
#
# `cargo tauri build --bundles appimage` downloads three things before it
# assembles an AppImage -- AppRun, linuxdeploy and its AppImage plugin -- with
# no checksum, the last from a URL whose content changes under the same name
# (a `continuous` release). The last two are executed on the runner and
# AppRun ends up inside what people install. (linuxdeploy's GTK and GStreamer
# plugins come inside the bundler since 2.10.) The bundler only downloads a
# file that is not already in its tools directory
# (`if !path.exists()` in crates/tauri-bundler/src/bundle/linux/appimage/
# linuxdeploy.rs), so filling that directory first, from this table, means a
# changed upstream file fails here, loudly, instead of shipping.
#
# A fourth is not the bundler's: the appimagetool inside the AppImage plugin
# downloads the runtime that starts the finished AppImage, from type2-runtime's
# `continuous` release, unless LDAI_RUNTIME_FILE names a file. The table has
# it too, from a versioned release; set LDAI_RUNTIME_FILE to the copy here.
#
# <cache-dir> is where the bundler looks: `$XDG_CACHE_HOME/tauri`, or
# `~/.cache/tauri` (it asks the `dirs` crate for the cache directory, and
# `bundle.useLocalToolsDir` is off). <arch> defaults to this machine's; the
# bundler names the tools after the first part of the build target, which on
# Linux is `uname -m`. Only x86_64 is built by release.yml, so it is the only
# one pinned; another architecture fails below rather than being left to the
# bundler's unchecked download.
#
# The table is for @tauri-apps/cli 2.12.6 (tauri-bundler 2.10.6), the version
# pinned in ui/package.json. Moving that means reading linuxdeploy.rs's
# `prepare_tools` again: a file or URL it gained is downloaded unchecked, and
# one it lost would be fetched here for nothing.
#
# How the digests were made, so they can be made again: each URL was fetched
# and hashed -- AppRun on 2026-11-20, linuxdeploy on 2026-12-02, the rest on
# 2026-12-01 -- and GitHub's own `digest` for the release assets agrees where
# it publishes one. linuxdeploy-plugin-appimage is the newest versioned
# release, not the `continuous` one the bundler reads: upstream's CI rebuilds
# that on the 1st of every month, whether or not its source changed, and a
# digest pinned to it stopped the release build each time. Without a file here
# the bundler would download that one unchecked.
#
# The bundler also rewrites three bytes of the linuxdeploy AppImage in place
# (a `dd` over its magic, so desktop integration tools ignore it). A tools
# directory a build has already used therefore no longer matches its digest;
# a file that does not match is fetched again rather than trusted, so this
# is safe to re-run on a machine that has built before.
set -euo pipefail

dir=${1:?usage: appimage-tools.sh <cache-dir> [arch]}
arch=${2:-$(uname -m)}

# <name in the cache> <sha256> <size in bytes> <url>
tools() {
  case "$arch" in
    x86_64)
      cat <<'EOF'
AppRun-x86_64 f30140a43a0a59e46db21bdefdf749b9e9f2c6946e92afabbacf98b8ae73fb4f 31552 https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64
linuxdeploy-07333c6-x86_64.AppImage 36a2d7e274d12e1050d0e9ecfe11d339ed54720b2bec464c286d53f8b07f5c62 19810808 https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy-07333c6/linuxdeploy-x86_64.AppImage
linuxdeploy-plugin-appimage.AppImage 992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3 15889136 https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-appimage-x86_64.AppImage
runtime-x86_64 2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d 944632 https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
EOF
      ;;
    *)
      echo "no pinned AppImage tools for $arch; add them to $0" >&2
      return 1
      ;;
  esac
}

# Read from stdin, as sherpa-archives.sh's does and for its reason.
sha256() {
  if command -v sha256sum >/dev/null; then sha256sum <"$1" | cut -d' ' -f1
  else shasum -a 256 <"$1" | cut -d' ' -f1
  fi
}

table=$(tools)
mkdir -p "$dir"
while read -r name want size url; do
  path="$dir/$name"
  if [ -f "$path" ] && [ "$(sha256 "$path")" = "$want" ]; then
    echo "$name: ok (already here)"
    continue
  fi
  # Whatever is there is not the pinned file: a bundler's patched copy, or
  # something else. Replace it; never keep it.
  rm -f "$path" "$path.part"
  # `--max-filesize` stops a changed asset filling the runner's disk before
  # the digest gets a say.
  curl -fsSL --retry 3 --max-filesize "$((size * 2))" -o "$path.part" "$url"
  got=$(sha256 "$path.part")
  if [ "$got" != "$want" ]; then
    rm -f "$path.part"
    echo "$name: SHA-256 $got, expected $want ($url)" >&2
    exit 1
  fi
  # The mode the bundler gives what it downloads itself.
  chmod 770 "$path.part"
  mv "$path.part" "$path"
  echo "$name: ok"
done <<<"$table"
