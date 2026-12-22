# The shell's pipelines with built-ins, functions and compound commands
# (S1, 0.2.62; scripts/run-shell-pipe-test.sh runs this in the guest).
# Each check prints "PT ok WHAT" or "PT FAIL WHAT: got ..."; the last line
# is "PT done FAILS".
fails=0
t() {
    if [ "$2" = "$3" ]; then echo "PT ok $1"; else echo "PT FAIL $1: got [$2], wanted [$3]"; fails=$((fails + 1)); fi
}

t "programs only" "$(yes | head -1)" "y"
t "a loop writing for ever, to head" "$(while true; do echo y; done | head -1)" "y"
t "a built-in first" "$(echo hi | wc -c | tr -d ' ')" "3"
up() { tr a-z A-Z; }
t "a function in the middle" "$(echo abc | up | cat)" "ABC"
t "a function last" "$(echo abc | up)" "ABC"
echo x | read v
t "read last sets the variable" "$v" "x"
t "a loop last" "$(printf 'a\nb\n' | while read l; do printf '<%s>' "$l"; done)" "<a><b>"
X=5
t "a variable not exported, in a part" "$({ echo $X; } | cat)" "5"
p1=$$
t "\$\$ in a part" "$({ echo $$; } | cat)" "$p1"
false
t "\$? in a part" "$({ echo $?; } | cat)" "1"
set -- p q
t "positional parameters in a part" "$({ echo $2; } | cat)" "q"
cd /tmp
t "the folder in a part" "$({ pwd; } | cat)" "/tmp"
cd /
alias hey='echo hey'
t "an alias first" "$(hey | cat)" "hey"
{ echo a; } | false
t "status: the last part's" "$?" "1"
false | { cat; }
t "status: a compound command last" "$?" "0"
t "three built-ins" "$(echo one | { read a; echo "$a two"; } | { read b; echo "$b three"; })" "one two three"
t "a part's own redirection" "$({ echo err >&2; } 2>&1 | cat)" "err"
t "a here-document (one after another)" "$(cat <<END | { read z; echo "[$z]"; }
hd
END
)" "[hd]"

# tail -f into a loop: lines as they come, not when tail ends. The loop
# stops at the second line; a line added 3 s later finds the loop gone, so
# tail stops too (the reader gone: EPIPE)
echo first > /tmp/pt-f
rm -f /tmp/pt-s /tmp/pt-t
s=$(date +%s)
sh -c 'sleep 3; echo third >> /tmp/pt-f' &
tail -f /tmp/pt-f | while read l; do
    [ "$l" = first ] && { date +%s > /tmp/pt-t; echo second >> /tmp/pt-f; }
    [ "$l" = second ] && { echo seen > /tmp/pt-s; break; }
done
e=$(date +%s)
t "tail -f into a loop: both lines" "$(cat /tmp/pt-s 2>/dev/null)" "seen"
g=$(cat /tmp/pt-t 2>/dev/null || echo 99999999999)
if [ $((g - s)) -le 1 ] && [ $((e - s)) -ge 2 ]; then t "tail -f into a loop: as they came, tail stopped by the next line" ok ok
else t "tail -f into a loop: as they came, tail stopped by the next line" "first after $((g - s)) s, end after $((e - s)) s" "first at once, end after 3 s"; fi
printf 'a\nb\n' > /tmp/pt-r
t "a loop reading a file (done < FILE)" "$(while read -r l; do printf '<%s>' "$l"; done < /tmp/pt-r)" "<a><b>"
while read -r l; do last=$l; done < /tmp/pt-r
t "the same, not in \$( )" "$last" "b"
for i in 1 2; do echo $i; done > /tmp/pt-o
t "a loop's output to a file (done > FILE)" "$(cat /tmp/pt-o | tr -d '\n')" "12"
if true; then echo in; fi 2>&1 > /tmp/pt-o
t "if ... fi > FILE" "$(cat /tmp/pt-o)" "in"
echo "PT done $fails"
