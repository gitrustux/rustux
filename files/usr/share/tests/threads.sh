# Threads, locks, thread-local storage; 600 threads alive at once (2026-12-10: the system once had room for 256 tasks in all)
threadtest
# ps -T (2026-12-21): a line per thread, with its own name
ps -T | head -n 1
ps -T | grep -c ' ps$'
ps -T --json | grep -c '"name":"ps","process":"ps"'
