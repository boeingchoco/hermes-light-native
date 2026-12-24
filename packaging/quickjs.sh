#!/usr/bin/env bash
# Use libclang and its own builtin headers together. Mixing clang versions
# here leaves bindgen without the Windows integer types.
: "${LLVM_MINGW:?}"
if [[ -f $LLVM_MINGW/../lib/libclang.so ]]; then
    clang_home=$LLVM_MINGW/..
else
    clang_home=${CLANG_HOME:-/usr/lib/llvm-18}
fi
export LIBCLANG_PATH=$clang_home/lib
headers=("$clang_home"/lib/clang/*/include)
export BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnullvm="--target=x86_64-w64-windows-gnu -nostdinc -isystem ${headers[0]} -isystem $LLVM_MINGW/../x86_64-w64-mingw32/include"
