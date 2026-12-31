set -e
cd $WORK/dead-1212/ksrc
git checkout -q HEAD~1 -- src/event.rs
python3 - <<'EOF'
p = "src/event.rs"
s = open(p).read()


def rep(o, n):
    global s
    assert s.count(o) == 1, o[:60]
    s = s.replace(o, n)


rep("use alloc::sync::Arc;\n", "use alloc::{sync::Arc, vec::Vec};\n")
rep("pub fn get_event_stat(", """/// The service of `scheme` ended (redox-rpi#1222): wake every queue that
/// waits on one of its files with EVENT_HUP (always delivered), so a program
/// in `poll()` sees POLLHUP and its next call on the file gives ENODEV, and
/// drop those registrations, as no event will come from the service any
/// more. A registration made after this fails with ENODEV, which `poll()`
/// already shows as POLLHUP (scheme/event.rs).
pub fn scheme_gone(scheme: SchemeId, token: &mut CleanLockToken) {
    let numbers: Vec<usize> = REGISTRY
        .read(token.token())
        .keys()
        .filter(|key| key.scheme == scheme)
        .map(|key| key.number)
        .collect();
    for number in numbers {
        trigger(scheme, number, EventFlags::EVENT_HUP, token);
        unregister_file(scheme, number, token);
    }
}

pub fn get_event_stat(""")
open(p, "w").write(s)
print("ok")
EOF
git add -A
git -c user.name=stephan-xyz -c user.email=stephan@zehrer.xyz commit -q --amend -F - <<'EOF'
event: wake waiters on the files of a service that is gone (redox-rpi#1222)

A program that waited for an event on a file of a service (in poll() or
on an event queue) was not told when the service ended: poll() without
a timeout waited for good.

When a service is gone (UserInner::scheme_gone, redox-rpi#1212), every
queue that waits on one of its files now gets EVENT_HUP, which is always
delivered, and those registrations are dropped. poll() shows POLLHUP for
the file, and the next call on it gives ENODEV. A poll() that begins
after the service ended already gets POLLHUP: the registration fails
with ENODEV, which the call of the event scheme reports as EVENT_HUP.
EOF
git diff HEAD~1 --stat
rm -f ../m/patches/kernel/0106-*
git format-patch -q --zero-commit -N --start-number 106 -o ../m/patches/kernel HEAD~1
sed -n '/^---$/,$p' ../m/patches/kernel/0106-*.patch
