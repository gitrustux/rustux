# which, file and tree (2026-12-22)
d=/tmp/rt-lookup
rm -rf $d; mkdir $d; cd $d
which tree
which no-such-command-here || echo which-says-1
PATH=/opt/bin:/bin which -a ls
mkdir -p tools/bin; echo 'echo mine' > tools/bin/mytool
PATH=$d/tools/bin:/bin which mytool
which ./tools/bin/mytool
which ./tools || echo a-folder-is-not-a-command
printf 'plain words\n' > a.txt
printf 'caf\303\251\r\n' > b.txt
printf '#!/bin/sh\necho hi\n' > s.sh; chmod +x s.sh
printf '{"name": "x", "n": [1, 2]}\n' > c.json
printf '<!DOCTYPE html>\n<p>hi</p>\n' > p.html
printf '\000\001\002\003' > blob
touch empty
echo zipped | gzip > z.gz
file a.txt b.txt s.sh c.json p.html blob empty z.gz tools
file -b /bin/hwinfo | cut -c1-14
file nowhere || echo file-says-1
mkdir -p t/one/deep t/two; touch t/one/a t/one/deep/b t/two/c t/.hidden t/top
tree t
tree -L 1 t
tree -d t
tree -a -L 1 t
tree t/top || echo tree-says-1
cd /
rm -rf $d
