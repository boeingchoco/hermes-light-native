#!/usr/bin/env bash
# Downloads the two tools of the Windows build into a folder and prints the variables build-windows.sh needs:
#   eval "$(packaging/get-tools.sh ~/.cache/hermes-light-tools)"
set -euo pipefail

dir=$(realpath -m "${1:?usage: get-tools.sh DIR}")
mkdir -p "$dir"

# get FOLDER URL SHA256: unpacks an archive once, without its top folder
get() {
  [ -e "$dir/$1/.done" ] && return
  local archive=$dir/$1.download
  curl -fsSL --retry 3 -o "$archive" "$2"
  echo "$3  $archive" | sha256sum -c --quiet >&2
  rm -rf "${dir:?}/$1" && mkdir "$dir/$1"
  tar xf "$archive" -C "$dir/$1" --strip-components=1
  rm "$archive"
  touch "$dir/$1/.done"
}

get llvm-mingw \
  https://github.com/mstorsjo/llvm-mingw/releases/download/20261215/llvm-mingw-20261215-ucrt-ubuntu-22.04-x86_64.tar.xz \
  7f4e94c4c3a22644d55d161c15c3c0cb4aae2373a83af87e460bb8c0af7058be
# NSIS 3.12 with the WinShell plugin
get nsis \
  https://github.com/electron-userland/electron-builder-binaries/releases/download/nsis%401.2.1/nsis-bundle-3.12.tar.gz \
  56997fdefe25e7928a1a68b4583d08b240b66cf660234053b20131a74cc082f4

echo "export LLVM_MINGW=$dir/llvm-mingw/bin"
echo "export MAKENSIS=$dir/nsis/makensis"
