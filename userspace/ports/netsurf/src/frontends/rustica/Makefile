#
# Makefile for NetSurf's Rustica frontend (2026-12-04, W2; Rustica's
# browser, userspace/rust/browser). NetSurf's core and a few files of the
# framebuffer frontend (its plotters on a libnsfb RAM surface, FreeType
# fonts, bitmaps, the scheduler, resources) built into a library the
# browser's Rust program links: rustica.c is the glue (rxns.h). The
# program built here (nsrx) is only the library's test of linking.
#

CFLAGS += -std=c99 -g -Dnsframebuffer -Dsmall

CFLAGS += '-DNETSURF_FB_RESPATH="$(NETSURF_FB_RESPATH)"'
CFLAGS += '-DNETSURF_FB_FONTPATH="$(NETSURF_FB_FONTPATH)"'
CFLAGS += '-DNETSURF_FB_FONT_SANS_SERIF="$(NETSURF_FB_FONT_SANS_SERIF)"'
CFLAGS += '-DNETSURF_FB_FONT_SANS_SERIF_BOLD="$(NETSURF_FB_FONT_SANS_SERIF_BOLD)"'
CFLAGS += '-DNETSURF_FB_FONT_SANS_SERIF_ITALIC="$(NETSURF_FB_FONT_SANS_SERIF_ITALIC)"'
CFLAGS += '-DNETSURF_FB_FONT_SANS_SERIF_ITALIC_BOLD="$(NETSURF_FB_FONT_SANS_SERIF_ITALIC_BOLD)"'
CFLAGS += '-DNETSURF_FB_FONT_SERIF="$(NETSURF_FB_FONT_SERIF)"'
CFLAGS += '-DNETSURF_FB_FONT_SERIF_BOLD="$(NETSURF_FB_FONT_SERIF_BOLD)"'
CFLAGS += '-DNETSURF_FB_FONT_MONOSPACE="$(NETSURF_FB_FONT_MONOSPACE)"'
CFLAGS += '-DNETSURF_FB_FONT_MONOSPACE_BOLD="$(NETSURF_FB_FONT_MONOSPACE_BOLD)"'
CFLAGS += '-DNETSURF_FB_FONT_CURSIVE="$(NETSURF_FB_FONT_CURSIVE)"'
CFLAGS += '-DNETSURF_FB_FONT_FANTASY="$(NETSURF_FB_FONT_FANTASY)"'

LDFLAGS += -lm

NETSURF_USE_FREETYPE2 := AUTO
NETSURF_FEATURE_FREETYPE2_CFLAGS := -DFB_USE_FREETYPE
$(eval $(call pkg_config_find_and_add_enabled,FREETYPE2,freetype2,freetype2))

LDFLAGS += -Wl,--whole-archive
$(eval $(call pkg_config_find_and_add,libnsfb,libnsfb))
LDFLAGS += -Wl,--no-whole-archive

# The messages, split as the framebuffer frontend's (its res/ folder is the
# app's resources)
MESSAGES_FILTER=fb
MESSAGES_TARGET=frontends/framebuffer/res

CFLAGS += -D_POSIX_C_SOURCE=200809L -D_XOPEN_SOURCE=700 -D_BSD_SOURCE \
	  -D_DEFAULT_SOURCE -D_NETBSD_SOURCE

# rustica.c, and the framebuffer frontend's files it uses (each fb_*.c
# includes one)
S_FRONTEND := rustica.c main.c fb_framebuffer.c fb_schedule.c fb_bitmap.c \
	fb_fetch.c fb_findfile.c fb_font_freetype.c

SOURCES = $(S_COMMON) $(S_IMAGE) $(S_BROWSER) $(S_FRONTEND)
EXETARGET := nsrx

# The libraries the browser links, for recipe.sh (make rustica-ldflags)
.PHONY: rustica-ldflags rustica-objects
rustica-ldflags:
	@echo 'RXNS-LDFLAGS: $(LDFLAGS)'
rustica-objects:
	@echo 'RXNS-OBJECTS: $(filter-out %frontends_rustica_main.o,$(OBJECTS))'

install-rustica:
package-rustica:
