#!/bin/sh
set -eu
cd "$(dirname "$0")"
object="$(mktemp)"
trap 'rm -f "$object"' EXIT
clang --target=aarch64-linux-android30 -O2 -ffast-math -fPIC -ffreestanding -fno-builtin -fasynchronous-unwind-tables -c boundary.c -o "$object"
"${LLD:-ld.lld}" -flavor gnu -shared --eh-frame-hdr --hash-style=gnu -z max-page-size=16384 -soname libboundary.so --strip-all "$object" -o boundary.so
