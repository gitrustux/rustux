# Zstandard 1.5.6 (https://github.com/facebook/zstd, tag v1.5.6; BSD,
# src/LICENSE): its decompressor only (lib/common, lib/decompress), unchanged
# but for its assembly (ZSTD_DISABLE_ASM), for "Content-Encoding: zstd" in
# libcurl (W2b, 2026-12-02)
F="-std=c99 -DZSTD_DISABLE_ASM -DZSTD_MULTITHREAD=0 -DZSTD_LEGACY_SUPPORT=0 -DXXH_NAMESPACE=ZSTD_ -Isrc/lib -Isrc/lib/common"
compile "$OBJ" "$F" src/lib/common/*.c src/lib/decompress/*.c
archive zstd "$OBJ"
headers . src/lib/zstd.h src/lib/zstd_errors.h
