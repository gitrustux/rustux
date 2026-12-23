# --json for the uutils commands (Rustux's own, 2026-12-23; docs/COMMANDS.md
# "Output"): one object per line; the fields that do not change from one
# run to the next
d=/tmp/rt-json
rm -rf $d; mkdir $d; cd $d
printf 'a b\nc\n' > f1; printf 'x\n' > .hid; ln -s f1 l; mkdir sub; printf 'hello\n' > sub/g
chmod 644 f1 .hid sub/g; chmod 755 sub
ls --json | grep -o '"name":"[^"]*","path":"[^"]*","type":"[^"]*"'
ls --json f1 | grep -o '"size":[0-9]*,"mode":"[0-7]*","perm":"[^"]*"'
ls --json -A | grep -c '"name"'
ls --json -a | grep -c '"name"'
ls --json -d sub | grep -o '"type":"[a-z]*"'
ls --json l | grep -o '"target":"[^"]*"'
ls --json -R | grep -o '"path":"[^"]*"'
ls -l --json f1 | grep -c '"perm":"rw-r--r--"'
ls -x --json; echo "ls -x: $?"
stat --json f1 l | grep -o '"type":"[a-z]*"'
stat --json -L l | grep -o '"type":"[a-z]*","size":[0-9]*'
stat --json f1 | grep -c '"inode":[0-9]*,"dev":[0-9]*,"blocks":[0-9]*'
wc --json f1 .hid
printf 'one two\n' | wc --json
du --json -s sub | grep -c '"path":"sub","bytes":[0-9]*,"disk_bytes":[0-9]*'
du --json -a sub | grep -o '"path":"sub/g","bytes":[0-9]*'
readlink --json l
realpath --json l | grep -o '"resolved":"[^"]*"'
md5sum --json f1
sha256sum --json f1 sub/g
cksum --json f1
X=1 printenv --json X
env X=1 echo --json
date --json -u | grep -c '"epoch":[0-9]*,"ns":[0-9]*,"utc":"20[0-9-]*T[0-9:]*Z"'
nproc --json | grep -c '"cpus":[0-9]*'
uname --json | grep -o '"sysname":"[^"]*"' | grep -c sysname
id --json | grep -o '"uid":[0-9]*' | head -1 | grep -c uid
whoami --json | grep -c '"user":'
env pwd --json
df --json / | grep -c '"mounted_on":"/","bytes":[0-9]*'
ls --json nothing-here; echo "missing: $?"
cd /; rm -rf $d
