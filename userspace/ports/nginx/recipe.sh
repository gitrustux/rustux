# nginx 1.30.8 (https://github.com/nginx/nginx, tag release-1.30.8;
# BSD-2-Clause, LICENSE): the web server, 2026-12-03 (the server stack,
# docs/SERVER.md). Its configure's output made for Rustux once and kept
# in objs/ (README.md says how). A master and worker processes (fork,
# since 2026-12-03), events by poll, regular expressions by PCRE2 (the
# pcre2 port). One change to its sources, marked __rustux__ in
# src/os/unix/ngx_channel.c: no descriptors pass over sockets on Rustux
# yet, so a worker told of another's channel gets none; nginx copes, and
# it is not an alert at every start.
F="-Isrc/core -Isrc/event -Isrc/event/modules -Isrc/event/quic -Isrc/os/unix -Iobjs -Isrc/http -Isrc/http/modules"
F+=" -std=gnu99"
# shellcheck disable=SC2046
compile "$OBJ" "$F" $(cat sources.txt) objs/ngx_modules.c
program nginx "$OBJ" pcre2-8 z
