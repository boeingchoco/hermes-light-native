#!/usr/bin/env bash
# Use libclang and its own builtin headers together. Mixing clang versions
# here leaves bindgen without the Windows integer types.
# Takes $CLANG_HOME, the one of llvm-mingw or the newest of the system, whichever is complete.
: "${LLVM_MINGW:?}"
clang_home=
while read -r home; do
    if compgen -G "$home/lib/libclang.so*" >/dev/null || compgen -G "$home/lib/libclang-[0-9]*.so*" >/dev/null; then
        headers=("$home"/lib/clang/*/include)
        [[ -f ${headers[0]}/stddef.h ]] && clang_home=$home && break
    fi
done < <(printf '%s\n' "${CLANG_HOME:-$LLVM_MINGW/..}"; printf '%s\n' /usr/lib/llvm-* | sort -rV)
if [[ -z $clang_home ]]; then
    echo "no libclang with its headers found: install libclang-dev or set CLANG_HOME" >&2
    exit 1
fi
export LIBCLANG_PATH=$clang_home/lib
export BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnullvm="--target=x86_64-w64-windows-gnu -nostdinc -isystem ${headers[0]} -isystem $LLVM_MINGW/../x86_64-w64-mingw32/include"
