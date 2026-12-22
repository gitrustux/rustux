// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _SYS_IOCTL_H
#define _SYS_IOCTL_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

// Linux's request numbers (direction, size, type, number), for programs
// that name driver requests this way (2026-12-09, SV3)
#define _IOC(dir, type, nr, size) (((unsigned long)(dir) << 30) | ((unsigned long)(size) << 16) | ((unsigned long)(type) << 8) | (unsigned long)(nr))
#define _IO(type, nr) _IOC(0U, (type), (nr), 0)
#define _IOW(type, nr, t) _IOC(1U, (type), (nr), sizeof(t))
#define _IOR(type, nr, t) _IOC(2U, (type), (nr), sizeof(t))
#define _IOWR(type, nr, t) _IOC(3U, (type), (nr), sizeof(t))

struct winsize { unsigned short ws_row, ws_col, ws_xpixel, ws_ypixel; };

#define TCGETS     0x5401
#define TCSETS     0x5402
#define TCSETSW    0x5403
#define TCSETSF    0x5404
// Linux's termios2 forms (struct termios2 in <asm/termbits.h>: the kernel's
// termios with 19 control characters, then the speeds); rustix, and so
// crossterm, asks with these first (2026-12-10, termscp)
#define TCGETS2    0x802C542A
#define TCSETS2    0x402C542B
#define TCSETSW2   0x402C542C
#define TCSETSF2   0x402C542D
#define TIOCGWINSZ 0x5413
#define TIOCSWINSZ 0x5414
#define FIONREAD   0x541B
#define SIOCINQ    FIONREAD
#define FIONBIO    0x5421
#define FIOASYNC   0x5452
#define FIONCLEX   0x5450
#define FIOCLEX    0x5451

int ioctl(int fd, unsigned long req, ...);

#ifdef __cplusplus
}
#endif

#endif
