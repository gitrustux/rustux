/* For musl 1.2.5's wide-character, fnmatch and glob code here (MIT,
 * COPYRIGHT): what its own features.h gives it (2026-12-03) */
#ifndef _RX_MUSL_FEATURES_H
#define _RX_MUSL_FEATURES_H
#define hidden __attribute__((__visibility__("hidden")))
#define weak_alias(old, new) extern __typeof(old) new __attribute__((__weak__, __alias__(#old)))
#define __strchrnul strchrnul
#endif
