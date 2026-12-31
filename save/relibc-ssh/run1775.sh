# #1775: pkg lock. run1775.sh IMAGE TAG   (CASES: par kill)
#   par:  install cosmic-files; at its first .pkgar.* file in /usr/bin: pkg list (must not wait), then install gettext
#   kill: install cosmic-files, Ctrl-C at the first file, install gettext; again with kill -KILL and remove gettext;
#         then a lock naming a live non-pkg process (pid 1), remove gettext
set -e
cd ~/rpi-project/ssh
S=~/rpi-project/scratch/ssh; T=$S/t; C=$S/c1775; mkdir -p $C/serve; TAG=$2
D() { $T/d.sh "$@" | tr -d "\r\000" | grep -av "^experiments:\|^root:\|^exit$" || true; }
SRV=$(. ./scripts/lab-env.sh; echo $REDOX_BUILD_SERVER); test -n "$SRV"
if ss -ltn | grep -qE ":8769 "; then echo "port 8769 busy"; exit 1; fi
cat > $C/serve/p.ion <<'ION'
let dir = @args[1]
let p1 = @args[2]
let p2 = @args[3]
ion -c "pkg --yes install $p1 > /tmp/p1.out ^> /tmp/p1.err; echo \$? > /tmp/p1.rc" &
let n = 0
while test $n -lt 200000
  if test -n "$(ls -a $dir | grep '^\.pkgar\.')"
    echo SEEN > /tmp/seen
    cat /var/lib/pkg.lock > /tmp/lock.during
    grep pkg /scheme/sys/context > /tmp/ctx.during
    pkg list > /tmp/list.out ^> /tmp/list.err
    echo $? > /tmp/list.rc
    if test -e /tmp/p1.rc
      echo after > /tmp/list.when
    else
      echo during > /tmp/list.when
    end
    ion -c "pkg --yes install $p2 > /tmp/p2.out ^> /tmp/p2.err; echo \$? > /tmp/p2.rc"
    exit
  end
  let n += 1
end
echo NOTSEEN > /tmp/seen
ION
cat > $C/serve/k.ion <<'ION'
let dir = @args[1]
let p1 = @args[2]
let sig = @args[3]
pkg --yes install $p1 > /tmp/k.out ^> /tmp/k.err &
let n = 0
while test $n -lt 200000
  if test -n "$(ls -a $dir | grep '^\.pkgar\.')"
    kill -$sig $(pgrep pkg)
    echo SEEN > /tmp/kseen
    exit
  end
  let n += 1
end
echo NOTSEEN > /tmp/kseen
ION
setsid python3 -m http.server 8769 --bind 127.0.0.1 --directory $C/serve > /dev/null 2>&1 < /dev/null & HP=$!
Q=
qstop() { [ -n "$Q" ] && kill $Q 2>/dev/null || true; for p in $(pgrep -f "c1775/k.img"); do kill -9 $p || true; done; sleep 2; Q=; }
trap 'qstop; kill $HP 2>/dev/null || true; rm -f $C/k.img' EXIT
boot() {
  LOG=$C/serial-$TAG-$CASE-$1.log
  setsid python3 $T/qboot.py $C/k.img 12541 $LOG > /dev/null 2>&1 < /dev/null & Q=$!
  for i in $(seq 30); do sleep 1; DP=$(tr -d "\r" < $LOG 2>/dev/null | grep -ao "devsh on 127.0.0.1:[0-9]*" | head -1 | cut -d: -f2); [ -n "$DP" ] && break; done; export DP
  for i in $(seq 180); do sleep 5; $T/d.sh "echo UP\$((1+1))" | grep -aq "UP2" && break; done
  echo "boot $1: $(tr -d "\r" < $LOG | grep -ao "redox-rpi v[^ ]*" | head -1)"
  D "echo 'http://$SRV:8080/pkg' > /etc/pkg.d/40_redox-rpi" "curl -s -o /tmp/p.ion http://10.0.2.2:8769/p.ion" "curl -s -o /tmp/k.ion http://10.0.2.2:8769/k.ion" > /dev/null
}
left() { D "ls -aR /usr /etc /home ^> /dev/null | grep -c '^\.pkgar\.'" | grep -aE "^[0-9]+$" | head -1; }
state() { D "cat /etc/pkg/packages.toml" | grep -aoE "cosmic-files|gettext" | sort -u | tr "\n" " "; }
lockf() { D "cat /var/lib/pkg.lock ^> /dev/null || echo none" | grep -aE "^[0-9]+$|^none$" | head -1; }
rcof() { D "cat $1" | grep -aE "^[0-9]+$" | head -1; }
# run a pkg command in the guest and wait for it: run NAME "ARGS"
run() {
  D "rm -f /tmp/$1.rc" "ion -c \"pkg --yes $2 > /tmp/$1.out ^> /tmp/$1.err; echo \\\$? > /tmp/$1.rc\" &" > /dev/null
  for i in $(seq 120); do sleep 5; [ -n "$(rcof /tmp/$1.rc)" ] && break; done
  echo "  pkg $2: rc $(rcof /tmp/$1.rc); waiting line: $(D "cat /tmp/$1.err" | tr "\r" "\n" | grep -a "Waiting" | head -1 | cut -c1-120)"
  echo "    stderr tail: $(D "cat /tmp/$1.err" | tr "\r" "\n" | grep -aiE "error|fail" | head -2 | tr "\n" "|" | cut -c1-200)"
}
for CASE in ${CASES:-par kill}; do
  echo "== $CASE"
  cp $1 $C/k.img; boot 1
  echo "  before: lock $(lockf); state: $(state)"
  if [ $CASE = par ]; then
    D "ion /tmp/p.ion /usr/bin cosmic-files gettext &!" > /dev/null
    for i in $(seq 240); do sleep 5; [ -n "$(rcof /tmp/p1.rc)" ] && [ -n "$(rcof /tmp/p2.rc)" ] && break; done
    echo "  watcher: $(D "cat /tmp/seen" | grep -a SEEN); lock during: $(D "cat /tmp/lock.during" | grep -aE "^[0-9]+$")"
    echo "  pkg in /scheme/sys/context: $(D "cat /tmp/ctx.during" | grep -a pkg | head -3 | tr -s " " | tr "\n" "|")"
    echo "  pkg list during the install: rc $(rcof /tmp/list.rc), finished $(D "cat /tmp/list.when" | grep -aE "during|after"), lines $(D "cat /tmp/list.out" | grep -acv "^\s*$")"
    echo "  rc cosmic-files: $(rcof /tmp/p1.rc); rc gettext: $(rcof /tmp/p2.rc)"
    echo "  gettext waiting line: $(D "cat /tmp/p2.err" | tr "\r" "\n" | grep -a "Waiting" | head -1 | cut -c1-120)"
    for f in p1 p2; do echo "  $f errors: $(D "cat /tmp/$f.err" | tr "\r" "\n" | grep -aiE "error|fail" | head -2 | tr "\n" "|" | cut -c1-200)"; done
    echo "  binaries: $(D "ls /usr/bin/cosmic-files /usr/bin/gettext" | grep -a "^/usr/bin" | tr "\n" " ")"
  else
    for SIG in INT KILL; do
      D "rm -f /tmp/kseen" "ion /tmp/k.ion /usr/bin cosmic-files $SIG &!" > /dev/null
      for i in $(seq 120); do sleep 2; D "cat /tmp/kseen" | grep -aq SEEN && break; done
      sleep 3
      echo "  kill -$SIG at the first file: $(D "cat /tmp/kseen" | grep -a SEEN); pkg left running: $(D "pgrep pkg" | grep -acE "^[0-9]+$"); lock after: $(lockf)"
      if [ $SIG = INT ]; then run a "install gettext"; else run b "remove gettext"; fi
      echo "  lock after: $(lockf); state: $(state)"
    done
    D "echo 1 > /var/lib/pkg.lock" > /dev/null
    echo "  lock set to pid 1 (init, not pkg): $(lockf)"
    run c "install gettext"
    echo "  lock after: $(lockf); state: $(state)"
    D "rm -f /var/lib/pkg.lock" "touch /var/lib/pkg.lock" > /dev/null
    echo "  empty lock: $(D "ls -l /var/lib/pkg.lock" | grep -a pkg.lock | tr -s " " | cut -d" " -f5-)"
    run d "remove gettext"
    echo "  lock after: $(lockf); state: $(state)"
    D "rm -f /var/lib/pkg.lock" "touch -d 2030-01-01 /var/lib/pkg.lock" > /dev/null
    echo "  empty lock dated after the clock: $(D "ls -l /var/lib/pkg.lock" | grep -a pkg.lock | tr -s " " | cut -d" " -f5-); clock: $(D "date" | grep -a 20 | head -1)"
    run e "install gettext"
    echo "  lock after: $(lockf); state: $(state)"
  fi
  echo "  after: lock $(lockf); state: $(state); .pkgar.* left: $(left); pkg-runs dir: $(D "ls -d /var/lib/pkg-runs ^> /dev/null || echo none" | grep -aE "none|pkg-runs" | head -1)"
  qstop
done
