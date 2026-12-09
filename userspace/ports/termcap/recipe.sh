# termcap (2026-12-09, SV3): Rustux's own, for programs that ask termcap
# how to drive the terminal (MariaDB's mariadb client, through its bundled
# readline). Rustux's terminals (the console, the Terminal app, ssh's
# clients) speak xterm's sequences, so there is no database: one entry,
# xterm's, whatever the name asked for. The size comes from TIOCGWINSZ.
compile "$OBJ" "" src/termcap.c
archive termcap "$OBJ"
headers . src/termcap.h
