# nghttp2 1.64.0 (https://github.com/nghttp2/nghttp2, tag v1.64.0; MIT,
# src/COPYING): its library (lib/), unchanged, for HTTP/2 in libcurl (W2b,
# 2026-12-02); include/nghttp2/nghttp2ver.h made from its nghttp2ver.h.in
F="-std=c99 -D_DEFAULT_SOURCE -DBUILDING_NGHTTP2 -DNGHTTP2_STATICLIB -DHAVE_ARPA_INET_H -DHAVE_NETINET_IN_H -DHAVE_STDDEF_H -DHAVE_TIME_H -Iinclude -Isrc/lib/includes -Isrc/lib"
compile "$OBJ" "$F" src/lib/*.c
archive nghttp2 "$OBJ"
headers nghttp2 src/lib/includes/nghttp2/nghttp2.h include/nghttp2/nghttp2ver.h
