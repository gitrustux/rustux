# Run by scripts/run-packages-test.sh (package step E2), fourth boot:
# repositories. The host serves https://10.0.2.2:8443/live, signed with
# a test key, behind a test CA; GET /switch/NAME (curl) chooses what is
# behind it: repo1, repo2 (a newer release), bad-index (Packages.gz
# changed after signing), bad-sig (signed by another key), bad-pkg (a
# package changed in the pool).
echo PKGTEST boot4
sw() { curl -sk https://10.0.2.2:8443/switch/$1; echo; }
rpg version
echo "== the image's source and key"
rpg source list
rpg key list
echo "== the channel; a source edited (2026-12-20: the stable suite blackfox; an older system's redfox line counts as stable's)"
updates set channel testing
rpg source list | grep rustux.com/download/rustica
rpg source edit 1 https://rustux.com/download/rustica redfox main
rpg source edit 1 ftp://example.org redfox main
updates set channel stable
rpg source list | grep rustux.com/download/rustica
updates set channel testing
updates set channel stable
rpg source list | grep rustux.com/download/rustica
grep '^channel' /etc/rpg/updates.conf
echo "== the test repository"
rpg source remove 1
rpg source remove 1
rm -f /etc/rpg/sources.list.d/drivers.list
cp /tmp/p/ca.pem /etc/rpg/ca-certificates.pem
rpg key add /tmp/p/test.pub.pem rpg-test
sw repo1
rpg source add https://10.0.2.2:8443/live redfox main
rpg update
echo "== a plain http:// source warned of (0.3.0)"
rpg source add http://10.0.2.2:9/none redfox main
rpg update
rpg source remove 2
rpg search greet
rpg show hello
rpg install -y hello
cat /opt/hello/version
echo "== where it came from (2026-12-17): the key that signed its source"
rpg key show /tmp/p/test.pub.pem
grep -A30 "^Package: hello$" /var/lib/rpg/status | grep -m1 "^Signed:"
rpg policy libgreet
rpg install -y tool
rpg list
echo "== a newer release"
sw repo2
rpg update
rpg list --upgradable
rpg hold libgreet
rpg upgrade -y
rpg unhold libgreet
rpg upgrade -y
cat /opt/hello/version
rpg list
echo "== autoremove"
rpg remove hello
rpg autoremove -y
rpg list
echo "== no answer, nothing done"
rpg install hello < /dev/null
rpg list
echo "== tampering"
sw bad-index
rpg update
echo "update status $?"
rpg search tool
sw bad-sig
rpg update
echo "update status $?"
sw bad-pkg
rpg update
rpg clean
rpg install -y hello
echo "install status $?"
rpg list
echo "== an unknown CA"
rm /etc/rpg/ca-certificates.pem
sw repo2
rpg update
echo "== as a user"
# (through the installer service: the same refusal, the CA being gone)
sudo -u nobody rpg update
echo "user update status $?"
sudo -u nobody rpg search tool
echo PKGTEST done4
poweroff
