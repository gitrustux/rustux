// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Linux's getrandom flags, for programs that include them from here
// (2026-12-07, SpiderMonkey); getrandom itself is in <sys/random.h>
#ifndef _LINUX_RANDOM_H
#define _LINUX_RANDOM_H

#ifndef GRND_NONBLOCK
#define GRND_NONBLOCK 1
#define GRND_RANDOM 2
#endif
#define GRND_INSECURE 4
// ioctl on /dev/urandom: the entropy count (always enough on Rustux)
#define RNDGETENTCNT 0x80045200

#endif
