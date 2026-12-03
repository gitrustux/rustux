# nginx 1.30.8 (https://github.com/nginx/nginx, tag release-1.30.8;
# BSD-2-Clause, LICENSE): the web server, 2026-12-03 (the server stack,
# docs/SERVER.md). Its sources unchanged; its configure's output made for
# Rustux once and kept in objs/ (README.md says how). One process
# (master_process off, daemon off: Rustux has no fork), events by poll,
# regular expressions by PCRE2 (the pcre2 port).
F="-Isrc/core -Isrc/event -Isrc/event/modules -Isrc/event/quic -Isrc/os/unix -Iobjs -Isrc/http -Isrc/http/modules"
F+=" -std=gnu99"
# shellcheck disable=SC2046
compile "$OBJ" "$F" $(cat sources.txt) objs/ngx_modules.c
program nginx "$OBJ" pcre2-8 z
