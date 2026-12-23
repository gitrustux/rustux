# Sourced (bash): rpg for this computer, and package versions in rpg's own
# order, the only order the scripts use for them (2026-12-23; sort -V is
# not Debian's: it takes 1.0-1 over 1.0+b1 and 1.0-9 over 1.0a, and file
# names leave the epoch out). Run from the repository's top folder.
#
#   RPG             rpg built for this computer (cargo), unless set already
#   ... | rpg_sort        the versions read (one a line; a repeat once,
#                         equal ones as 1.0 and 1.00 both, as read), oldest
#                         first; none: nothing
#   ... | rpg_newest [N]  the newest N (default 1), oldest first
#   rpg_newer A B         true if A is newer than B (not equal)
#
# A line that is not a version stops the script's pipeline with rpg's
# message (pipefail).
if [ -z "${RPG:-}" ]; then
    _hostt=$(rustc -vV | sed -n 's/^host: //p')
    (cd userspace/rust/rpg && cargo build -q --release --target "$_hostt" --target-dir "$PWD/../../build/rpg-host") || { echo "rpg did not build"; exit 1; }
    RPG=$PWD/userspace/build/rpg-host/$_hostt/release/rpg
    unset _hostt
fi
rpg_sort() {
    local v
    v=$(grep -v '^$' || true)
    [ -n "$v" ] || return 0
    # shellcheck disable=SC2086
    "$RPG" newest --all $v
}
rpg_newest() {
    local v
    v=$(grep -v '^$' || true)
    [ -n "$v" ] || return 0
    # shellcheck disable=SC2086
    "$RPG" newest --keep "${1:-1}" $v
}
rpg_newer() {
    [ "$1" != "$2" ] || return 1
    # (newest whichever comes first: equal ones are not newer)
    [ "$(printf '%s\n%s\n' "$1" "$2" | rpg_newest)" = "$1" ] && [ "$(printf '%s\n%s\n' "$2" "$1" | rpg_newest)" = "$1" ]
}
