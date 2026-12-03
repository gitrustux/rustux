# PCRE2 10.49 (https://github.com/PCRE2Project/pcre2, tag pcre2-10.49;
# BSD, LICENCE.md): the 8-bit library with Unicode, no JIT (it needs
# executable memory, which Rustux's mmap does not give) (2026-12-03, the
# server stack: nginx's regular expressions, PHP's preg_* functions).
# Sources unchanged: config.h is config.h.generic, pcre2.h
# pcre2.h.generic, pcre2_chartables.c pcre2_chartables.c.dist; the
# settings are the flags below.
F="-DHAVE_CONFIG_H -DPCRE2_CODE_UNIT_WIDTH=8 -DPCRE2_STATIC -DSUPPORT_PCRE2_8 -DSUPPORT_UNICODE"
F+=" -DHAVE_STDINT_H=1 -DHAVE_INTTYPES_H=1 -DHAVE_MEMMOVE=1 -DHAVE_STRERROR=1 -DHAVE_LIMITS_H=1 -DHAVE_UNISTD_H=1"
F+=" -DHAVE_BUILTIN_MUL_OVERFLOW=1 -DHAVE_ATTRIBUTE_UNINITIALIZED=1 -DHAVE_VISIBILITY=1"
compile "$OBJ" "$F" src/*.c
archive pcre2-8 "$OBJ"
headers . src/pcre2.h
