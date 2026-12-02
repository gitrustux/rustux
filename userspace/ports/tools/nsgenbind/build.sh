#!/bin/bash
# nsgenbind (https://github.com/netsurf-browser/nsgenbind, bfd1f0e; MIT,
# COPYING): NetSurf's generator of its JavaScript bindings (the .bnd files
# and WebIDL into C for Duktape), for the build machine. Built here with
# gcc, flex and bison, as its own Makefile does without NetSurf's build
# system. Usage: build.sh OUTDIR (writes OUTDIR/nsgenbind)
# Changed (Rustica, 2026-12-02): the operations and attributes it defines are
# configurable, and operations writable, as WebIDL has them (src/
# duk-libdom-interface.c), so polyfills can replace the stubs it makes for
# what NetSurf does not implement (querySelector and the rest)
set -euo pipefail
cd "$(dirname "$0")"
O=$1
mkdir -p "$O/gen"
[ -x "$O/nsgenbind" ] && [ -z "$(find build.sh src -newer "$O/nsgenbind")" ] && exit 0
for p in nsgenbind webidl; do
    bison -Wno-deprecated -Wno-other -d -t --define=api.prefix="{${p}_}" --output="$O/gen/$p-parser.c" --defines="$O/gen/$p-parser.h" "src/$p-parser.y"
    flex --outfile="$O/gen/$p-lexer.c" --header-file="$O/gen/$p-lexer.h" "src/$p-lexer.l"
done
gcc -O2 -std=c99 -D_BSD_SOURCE -D_DEFAULT_SOURCE -D_POSIX_C_SOURCE=200809L -DYYENABLE_NLS=0 -w \
    -I"$O/gen" -Isrc -o "$O/nsgenbind" \
    src/nsgenbind.c src/utils.c src/output.c src/webidl-ast.c src/nsgenbind-ast.c src/ir.c \
    src/duk-libdom.c src/duk-libdom-interface.c src/duk-libdom-dictionary.c src/duk-libdom-common.c \
    src/duk-libdom-generated.c "$O"/gen/*.c
