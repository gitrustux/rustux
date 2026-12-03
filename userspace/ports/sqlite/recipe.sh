# SQLite 3.54.1 (https://github.com/sqlite/sqlite, tag version-3.54.1;
# public domain, src/LICENSE.md): the amalgamation (sqlite3.c, made with
# its own `make sqlite3.c shell.c`), unchanged, as libsqlite3 and the
# sqlite3 shell (2026-12-03, the server stack: PHP's PDO and anyone's).
# Locking: Rustux has no POSIX record locks yet (fcntl F_SETLK), so the
# default VFS is unix-dotfile (a lock directory beside the database: safe
# between processes, one writer or reader at a time) and there is no WAL
# (it needs shared memory locks); threads as usual
F="-DSQLITE_THREADSAFE=1 -DSQLITE_DEFAULT_UNIX_VFS=\"unix-dotfile\" -DSQLITE_OMIT_WAL"
F+=" -DSQLITE_OMIT_LOAD_EXTENSION -DSQLITE_ENABLE_FTS5 -DSQLITE_ENABLE_RTREE -DSQLITE_ENABLE_MATH_FUNCTIONS"
F+=" -DSQLITE_ENABLE_COLUMN_METADATA -DSQLITE_DEFAULT_MEMSTATUS=0 -DHAVE_USLEEP=1 -DHAVE_LOCALTIME_R=1 -DHAVE_GMTIME_R=1"
F+=" -DSQLITE_OS_UNIX=1 -DSQLITE_MAX_MMAP_SIZE=0 -DHAVE_MREMAP=0"
compile "$OBJ" "$F" src/sqlite3.c
archive sqlite3 "$OBJ"
headers . src/sqlite3.h src/sqlite3ext.h
# The shell: sqlite3 (no readline: plain line input)
compile "$OBJ/shell" "$F -DSQLITE_OMIT_LOAD_EXTENSION" src/shell.c
program sqlite3 "$OBJ/shell" sqlite3
