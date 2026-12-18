# The C test programs no other test runs (2026-12-17: libctest and objtest
# had gone stale unnoticed): each must end "NAME: N passed, 0 failed"
# (spawntest: exit status 0, every process ran); only what fails is shown, so the
# counts can grow without changing this test's output
for t in libctest objtest ipctest systest fstest smptest; do
    out=$($t 2>&1)
    case "$out" in
    *"$t: "*" passed, 0 failed"*) echo "$t: ok" ;;
    *) echo "$out" | grep -E "FAIL|passed" ;;
    esac
done
if out=$(spawntest 2>&1); then echo "spawntest: ok"; else echo "$out"; fi
