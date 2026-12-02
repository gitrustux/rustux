# Brotli 1.1.0 (https://github.com/google/brotli, tag v1.1.0; MIT,
# src/LICENSE): its decoder only (c/common, c/dec, c/include), unchanged,
# for "Content-Encoding: br" in libcurl (W2b, 2026-12-02); one library,
# libbrotlidec, with the common part in it
F="-std=c99 -Isrc/c/include"
compile "$OBJ" "$F" src/c/common/*.c src/c/dec/*.c
archive brotlidec "$OBJ"
headers brotli src/c/include/brotli/*.h
