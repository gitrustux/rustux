# The tcc test's part in the guest (scripts/run-tcc-test.sh): /mnt holds
# the package and the sources. Each result is a line the test looks for.
rpg install -y /mnt/pkgs/tcc_*.rpg
echo "TCCPKG status=$?"
tcc -v
mkdir -p /tmp/tc && cd /tmp/tc || exit 1
printf '#include <stdio.h>\nint main(int argc, char **argv) { printf("hello from tcc, %%d args\\n", argc); return 0; }\n' > hello.c
tcc hello.c -o hello
echo "HELLO-CC status=$?"
./hello a b
echo "HELLO-RUN status=$?"
tcc -Wall -O2 /mnt/prog.c -o prog -lm -lpthread
echo "PROG-CC status=$?"
TCCTEST=set ./prog one
echo "PROG-RUN status=$?"
# several files, objects linked after
printf 'int twice(int x) { return 2 * x; }\n' > a.c
printf '#include <stdio.h>\nint twice(int);\nint main(void) { printf("twice: %%d\\n", twice(21)); return 0; }\n' > b.c
tcc -c a.c && tcc -c b.c && tcc a.o b.o -o ab && ./ab
echo "OBJS status=$?"
# tcc -run: compiled and run in tcc's own process (without thread-local
# variables, which TinyCC does not allow there)
TCCTEST=run tcc -DNO_TLS -run /mnt/prog.c two
echo "TRUN status=$?"
# a compile error is reported with its line
printf 'int main(void) { return x; }\n' > bad.c
tcc bad.c -o bad 2>&1
echo "BAD status=$?"
echo TCC-DONE
