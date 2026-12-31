set -e; source $HOME/.cargo/env; W=$WORK/pi400/lockfix; cd $W/base; G="git -c user.name=stephan-xyz -c user.email=stephan@zehrer.xyz"
P=$(ls $W/repo/patches/base/0263-*.patch); c=$(git log --format=%h --grep="^rootcheck: say" -1); tip=$(git rev-parse HEAD)
git add Cargo.lock; $G commit -q --fixup $c; GIT_SEQUENCE_EDITOR=: $G rebase -q -i --autosquash $c~1
n=$(git log --format=%h --grep="^rootcheck: say" -1); git format-patch -q -1 $n --stdout > $W/new.patch
diff $P $W/new.patch || true; cp $W/new.patch $P; git -C $W/repo diff --stat
rm -rf $W/base2; rev=$(awk '$1=="base"{print $2}' $W/repo/config/upstream.lock); git init -q $W/base2; cd $W/base2; git fetch -q --depth 1 https://gitlab.redox-os.org/redox-os/base.git $rev; git checkout -q FETCH_HEAD
git -c user.name=redox-rpi -c user.email=redox-rpi@localhost am -q $W/repo/patches/base/*.patch
echo "== wpa2"; cargo test --release --locked -p wpa2-psk --target x86_64-unknown-linux-gnu 2>&1 | grep -E "^test result|error" ; git status --short
echo "== metadata"; cargo metadata --locked --format-version 1 > /dev/null 2>$W/md && echo lock-ok; git status --short
cd $W/repo; ls scripts | grep -i patch; grep -rn "check-patches" .github docs/*.md | head -5; echo "== recipe"; cat patches/recipes/*base* 2>/dev/null | grep -n "locked\|cargo" | head; grep -n "locked\|CARGO\b.*=" $W/base2/Makefile | head
