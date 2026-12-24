// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Console protocol. A program's stdin, stdout and stderr are usually
// handles to the same channel, whose other end is the console service
// (init). Every message starts with a 32-bit op.
//
//   RX_CONSOLE_OP_WRITE  program -> console: bytes to print
//   RX_CONSOLE_OP_INPUT  console -> program: typed input; in the default
//                        (cooked) mode one message per line, ending in
//                        '\n'. A message with no bytes is end of input
//                        (Ctrl+D on an empty line). In raw mode, the bytes
//                        of each key as it is pressed (escape sequences for
//                        arrows and function keys, as xterm sends them).
//   RX_CONSOLE_OP_SET_MODE program -> console: u32 lflag, u32 iflag with the
//                        termios bits ICANON, ECHO, ISIG (lflag) and ICRNL
//                        (iflag); tcsetattr() sends it.
//
// Ctrl+C clears the typed line and raises RX_CONSOLE_SIGNAL_INTERRUPT on
// the program side of the channel; the shell watches for it, ends the
// program in the foreground and clears the signal. Ctrl+Z raises
// RX_CONSOLE_SIGNAL_SUSPEND the same way: the shell stops the program in
// the foreground (job control: fg, bg, jobs).

#ifndef RUSTUX_CONSOLE_H
#define RUSTUX_CONSOLE_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <rustux/syscalls.h>

#define RX_CONSOLE_OP_WRITE 1u
#define RX_CONSOLE_OP_INPUT 2u
#define RX_CONSOLE_OP_SET_MODE 3u

// Most bytes in one message after the op
#define RX_CONSOLE_MAX_DATA 4096u

#define RX_CONSOLE_SIGNAL_INTERRUPT RX_USER_SIGNAL_0
#define RX_CONSOLE_SIGNAL_SUSPEND (RX_USER_SIGNAL_0 << 1)

#ifdef __cplusplus
}
#endif

#endif
