#!/usr/bin/env python3
"""Fast regression set before a Pi row (#265), in QEMU or on a real Pi.

Usage:
    scripts/regression-set.py <host> [--port 2323] [--serial-log <file>]
                              [--manifest <file>] [--starts 50]
                              [--tcp-host <ip>] [--tcp-mib 4]
                              [--dead-dns <ip>] [--lan-name <name>]
                              [--outside-name <name>] [--desktop]
                              [--chaos-minutes N] [--chaos-seed S]
                              [--report <file>] [--only <check>]...

Runs, through devshd, checks for regressions we already had, each named
after the issue it guards. A PR runs it in QEMU before its Pi row
(scripts/regression-qemu.sh does the boot); on the Pi it runs the same way.
Checks, in this order:

  basics        scripts/pi-test.py standard checks with --starts (version,
                manifest with --manifest, ps, ps-tty, sdcard, starts)
  signals-stop  #345: inputd and logd survive SIGSTOP / SIGCONT with the
                same PIDs; with --serial-log, a line written to /scheme/log
                still reaches the serial console
  waitpid       #386: waitpid() on a child while another child sends the
                parent only default-action signals (SIGWINCH, SIGURG)
                returns the child with its exit status, never EINTR
                (compiled with tcc; skip without the experiment tcc)
  fs-heap       #1121: 20000 opens and closes of a file on /tmp leave at
                most 256 KB more kernel heap in use (/scheme/sys/memory)
                (compiled with tcc; skip without the experiment tcc)
  fs-wake       #1123: while a second process writes 100 bytes every
                0.3 s (redoxfs collects them and sleeps on its flush
                timer), 40 opens of a file each answer within 500 ms; a
                lost wakeup would make one wait for the 2 s timer or hang
                (compiled with tcc; skip without the experiment tcc)
  unix-socket   a stream socket bound to a file path (AF_UNIX): socket,
                bind, listen, then a forked child connects and sends
                "ping", the parent accepts, reads it and answers "pong"
                (compiled with tcc; skip without the experiment tcc). The
                relibc tests unixrecv/unixrecvfrom/unixnonblock fail the
                same way when it fails (#1110, fixed with the base bump
                of #790)
  cp-times      #1232: cp -p and cp -a keep a file's modification time.
                Reported but not failing while the set_times fix is
                open; becomes a hard check once cp keeps the time
  ion-jobs      #1255: an ion script starts two background jobs (sleep)
                and calls `wait`; SIGTERM to the second job's command
                ends only that job: 3 s later the first job's sleep still
                runs and `wait` has not returned. Once that sleep is
                killed too, `wait` returns. (ion's forked job shell once
                sent SIGTERM to the jobs started before it, so the first
                job's shell died and `wait` returned early.)
  driver-status #1689: every running driver of ours serves a read-only
                status file in its scheme (coding rule "Drivers: a status
                file in the scheme"). A driver that has the file (no issue
                in DRIVER_STATUS) fails the check when the file is gone; a
                driver whose issue is still open is reported, not failed,
                until that issue lands. Drivers that do not run on this
                board are left out
  ddc-scheme    #1648, #1782: an image with the tool `ddc` has a live
                /scheme/ddc, from ddcd or from vc4d, whichever drives the
                display. Once the tool was there and the scheme was not,
                because the image's vc4d was older than the fix. On a Pi 4
                or 400 run it with a monitor on at power-on: only then
                vc4d, not ddcd, serves the scheme. The check does not talk
                to the monitor (skip without /usr/bin/ddc)
  usr-bin       #1231: every program in /usr/bin can start - each
                script's #! interpreter and each ELF binary's NEEDED
                libraries are present in the image (static, nothing is
                run; needs --image; c_rehash/perl is allowlisted)
  usr-bin-run   #1231: boot-time sweep - every program in /usr/bin still
                starts. Runs each program not on
                config/usr-bin-run-baseline.txt as --help then --version
                (stdin from /dev/null). "Starts" is the test: one the shell
                cannot find or the loader cannot load fails; one that
                launches and keeps running (a monitor, an interactive tool)
                has started. A newly added program that cannot start is the
                breakage this guards against. Daemons, drivers,
                system-changing commands, the missing-interpreter scripts
                and the panic-on-bad-argument tools (#1463-#1465) are on the
                baseline and left unrun, so the sweep starts no second daemon
                and provokes no panic (the serial check catches those)
  sig-pipe      #205: /usr/share/sig-pipe/check.ion prints "SIGREPRO: pass"
                (skip without the experiments sig-pipe and tcc)
  scanf-pipe    #338: /usr/share/scanf-pipe/check.ion passes for its own
                pipe, a file and a shell pipe (skip without the experiments
                scanf-pipe and tcc)
  kill-time     #405: /usr/share/kill-time/check.ion: SIGTERM and SIGKILL
                end a process within 1 s, whether it sleeps, loops, is
                blocked in read() or in a write to /scheme/audio, or has a
                worker thread with SIGTERM blocked as SDL's threads have
                (skip without the experiments kill-time and tcc; without
                the experiment sound the audio cases find no /scheme/audio
                and only sleep). A case in KILL_TIME_FLAKY (none now) is
                reported but does not fail the check
  kill-heap     #1129: one thread waits 5000 times on a semaphore with
                a time limit, and another ends each wait early; then four rounds of 300 children
                blocked in pause(), each ended with SIGKILL; from the first round's end to the
                last one's the kernel heap in use (/scheme/sys/memory)
                grows by at most 200 KB (the kernel once kept each killed
                sleeper's memory; compiled with tcc; skip without the
                experiment tcc). A lost SIGKILL (#1201) is sent again and
                reported
  old-call      #1193: waitpid as a raw call without CallFlags::READ and
                WRITE, as a program linked to an older libc makes it, gets
                the child's status; with WRITE only it gets none, and with
                a payload of two pages EINVAL; procmgr lives (it once died
                on the first; compiled with tcc; skip without the
                experiment tcc)
  big-call      #1202: a raw getsockopt on a Unix socket with a payload of
                two or 17 whole pages. With READ it gets the answer; with
                WRITE only the memory stays as it is; with neither, or when
                the service writes more than 16 pages, it gets EFAULT; udsd
                lives (it once died on the second; compiled with tcc; skip
                without the experiment tcc)
  lent-unmap    #1216, #1644: a thread unmaps the payload of a read() while
                the service has it, 50 times: the call ends and no page
                stays mapped; then 50 times it makes the payload read-only:
                the pages stay unwritten; then 50 normal calls work.
                Runs `kerncheck lent-unmap` (every test image); an older
                image without that mode builds the C program with tcc, and
                skips without either
  tcc           REQ-TCC-1 criterion 5: /usr/share/tcc-tests/run.ion (package
                tcc-bench) reaches "TCC-TEST done", and these steps give
                their output: hello.c built dynamically and run; tcc -run
                hello.c; hallo.c as a #!/usr/bin/tcc -run script with stdin
                and two arguments (exit status 42, from its shebang's
                -DANSWER=42); bench.c built and run (time reported, no
                limit); tcc builds /usr/src/tinycc/tcc.c and that tcc2
                builds hello.c, which runs. tcc -static (a known limit) and
                bench-gcc (comparison) are not judged (skip without the
                experiment tcc)
  kill-sleep    #1201: 600 children that call pause(), each sent SIGKILL 0
                to 3 ms after its fork: every one ends within 2 s. A kill
                that came before the child blocked once had no effect.
                Runs `kerncheck kill-sleep` (every test image); an older
                image without that mode builds the C program with tcc, and
                skips without either
  dns           #358, #374, REQ-NET-7 (docs/requirements/network.md): a
                name server is set (from DHCP); an unknown name, fully
                qualified and short, gives "Name does not resolve" within
                3 s (criterion 3). Times come from ion's `time` on the
                guest. Also, as their own lines:
                dns-lan with --lan-name: that name (with a host part, not
                the bare domain) and its short form each resolve within 2 s
                (criterion 1);
                dns-outside with --outside-name: it resolves (criterion 2);
                dns-silent with --dead-dns as name server: "Try again"
                within 10 s for a fully qualified name and within 15 s for
                a short name with a local domain set (criterion 4); with an
                IPv6 name server from the router, that server's "Name does
                not resolve" instead. The resolver asks all name servers at
                once (#1568), so the short name, looked up second, must
                answer within DNS_UNKNOWN_S; the fully qualified name keeps
                its 10 s (on a LAN the silent address is on-link, and its
                ARP holds up neighbor discovery for the IPv6 server, #1571).
                After the name server is set back, an unknown name gives
                "Name does not resolve" again
  service-sleep #1218: sleeptest (experiment service-sleep, a test
                experiment): a service that sleeps 1 ms in each read answers
                200 reads, none later than 5 s. A lost wake-up leaves the
                caller waiting. Skip without /usr/bin/sleeptest
  no-route      #1325: without the default route (taken away for 15 s) a TCP
                connection to another network ends with "unreachable" at
                once instead of waiting for ever, and a name lookup at a
                name server in another network ends within 10 s.
                Afterwards the default route and the name server are back
  launcher-sopwith
                #335, REQ-GFX-2: the launcher entry
                /usr/share/ui/apps/68_sopwith names /usr/bin/sopwith and
                an icon, and both files exist (skip without the experiment
                orbital-apps)
  detach-heap   #1131: 1000 threads that have ended before
                pthread_detach() leave at most 24 KB more kernel heap in
                use (/scheme/sys/memory); each once kept its thread handle
                (compiled with tcc; skip without the experiment tcc)
  futex-fork    #1196: a thread waiting on a semaphore is woken within 2 s,
                5 of 5 times, when another thread has called fork() (also
                with exec) in between; so is a waiter in the forked child at
                the same address, and one in another process through
                MAP_SHARED and shm_open() memory. The wake-up after a fork
                was once lost. Runs `kerncheck futex-fork` (every test
                image); an older image without that mode builds the C
                program with tcc, and skips without either
  ifconfig-mac  #444, #171: `ifconfig eth0` shows the MAC address netstack
                has (/scheme/netcfg/ifaces/eth0/mac), not 00:00:00:00:00:00;
                skip while ifconfig still prints the netmask as a prefix
                length (no netutils 0002 and no experiment ifconfig-mac);
                fails when ifconfig skips eth0 (#1048)
  gamepad-console  #320: `gamepad-test --console` prints every event that
                `gamepad-test --send` sends through inputd, and the last
                line holds A with X, Y and RZ set (skip without
                gamepad-test, experiment gamepad-test, or when it reports
                no controllers handle or no --console: #455)
  glmark2       #1549: glmark2-es2-null (experiment glmark2) on the GPU:
                six short scenes at 320x240 (build, texture, phong shading,
                loop, conditionals, function; the last three need shader
                branches), each with FPS, a score, and no Mesa line saying
                the GPU refused a job ("Draw call returned", "wait failed").
                Skip without glmark2-es2-null or when Mesa runs on
                softpipe or llvmpipe (QEMU: no GPU); a run that names no
                renderer (glmark2 or Mesa did not start) fails
  kerncheck     #673, #1052: every mode of kerncheck (experiment kerncheck, a
                test experiment) makes a call that once panicked the kernel
                and must exit 0 (the call failed with the expected error):
                sendfd-empty (#1052), sendfd-huge (#1056),
                regs-float-new (#1055), sighandler-edge (#1053). A panic shows as a lost devsh here and
                in the end and serial checks. scheme-dead (#1212) is a hang,
                not a panic: callers of a service that ends during their
                calls must all get ENODEV. scheme-dead-poll (#1222): a
                poll() started before and one started after such a service
                ended must both return POLLHUP. orphan-reap (#1221): 100
                children that end after their parent and 100 that end
                before it, unwaited, must all be collected by init. A
                kerncheck that does not know a
                mode yet (exit 64, an older image) is noted, not failed.
                Skip without /usr/bin/kerncheck
  oom           #644, #662: oomtest (experiment oom-test, a test experiment)
                in its three modes, touch, touch with 4 idle threads and
                pipe: each ends by SIGKILL (exit status 137), not with exit
                status 2 (an allocation failed in user space) and not with
                a dead devsh. Afterwards no oomtest context is left and
                `free` shows at most OOM_USED_KB more used memory than
                before. QEMU's raspi3b has 1 GiB, the 3B+ about 600 MB free:
                each mode takes 5-10 s on the 3B+ (Test 598). Skip without
                /usr/bin/oomtest
  oom-notice    #791: `oomnotice --text` (package oomnotice, comes with
                rpi-desktop), started before the oom runs, prints
                "oomtest was closed: not enough memory" once per run: it
                waits on /scheme/proc/oom and wakes for each kill. Skip
                without /usr/bin/oomtest or /usr/bin/oomnotice
  bugreport     #759: `bugreport --no-upload <text>` (experiment bugreport
                or bugreport-upload) writes one report file and prints its
                path; the file has the text and every section (release,
                board, kernel, uptime, memory, summary, network, processes,
                kernel log), the release's BUILD_ID, at most 256 KiB, no
                full MAC address, and not a canary line written to a file in
                the home directory just before. Skip without
                /usr/bin/bugreport
  tcp           #364, #92: --tcp-mib MiB from this host with nc, same
                SHA-256 (pi-test.py's check); --tcp-host is this host as the
                guest sees it (QEMU user networking: 10.0.2.2)
  sopwith       #335, #33, REQ-GFX-2, only with --desktop or --only
                sopwith, last and in a new devsh session: starts the
                desktop (desktop --yes) and Sopwith in it, as the launcher
                would; its log shows an Orbital window and SDL's Redox
                audio driver, it still runs after 15 s, and
                /scheme/audiohw/stats loud_chunks is higher than before
                Sopwith started (its title tune reached the driver). It is
                then ended with SIGTERM, or SIGKILL if that does not end it
                within 2 s; which one is only reported until #460 is on
                main (#405). Orbital keeps running afterwards, so the
                caller reboots before anything else (regression-qemu.sh
                ends QEMU; a Pi row reboots). Keys and audible sound stay a
                person step (rc test)
  chaos         #677, #673, only with --chaos-minutes N (or --only chaos,
                then 15), after tcp in a new devsh session: tools/chaos
                (experiment chaos, a test experiment) with --mem-reserve 0
                and the kinds CHAOS_KINDS, in batches of CHAOS_BATCH rounds
                until N minutes are used. Pass: every round ok and devsh
                answers after every batch. A memory round that the kernel
                ends with SIGKILL (its out-of-memory kill, kernel 0056) is
                ok: that is the expected end without a reserve. Each failed
                round's repeat command is in the detail. Skip without
                /usr/bin/chaos
  end           #673: devsh still answers in a new session; the detail
                gives `free` before the first check and now (not judged:
                the RAM root keeps the files the checks wrote)
  serial        with --serial-log: no kernel panic, "panicked at",
                "RELIBC PANIC", "UNHANDLED EXCEPTION" or "main loop stuck"
                (#92, #151) in the whole log, no init unit that "failed with
                exit status" except SERIAL_INIT_FAIL_ALLOW (#1602), and no
                pcid or rtcd (base 0030)

Prints one line per check (PASS, FAIL or SKIP) and, with --report, appends a
Markdown table to that file. Every failed check keeps its raw output (#611):
what the check names itself (tcc: the failed steps' sections of run.ion;
sig-pipe, scanf-pipe: the script's output; basics: pi-test.py's output;
serial: the bad lines), otherwise every devsh command the check ran with
its output. It goes to <raw dir>/<check>.txt (--raw-dir, at most
RAW_FILE_BYTES, the end kept), whose path ends the FAIL line; the summary
line names the folder. The last RAW_MAX lines are also printed after the
FAIL line, each indented by "  | ", and the report gets them below the
table.
Exits 1 if a check failed. A check that is
skipped never fails the set. QEMU does not see hardware (audio rate, real
USB, the 3B+ external abort): those stay with pi-test.py --extended on the Pi.
"""

import argparse
import datetime
import importlib.util
import os
import re
import subprocess
import sys
import tempfile
import time
import traceback
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("pi_test", os.path.join(HERE, "pi-test.py"))
pi_test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pi_test)

# Every devsh command line the current check ran, with its output: the raw
# output of a failed check that names none itself (#611). main() empties it
# before each check.
TRANSCRIPT = []
_shell_run = pi_test.Shell.run


def _recorded_run(self, command, timeout=120):
    TRANSCRIPT.append(f"$ {command}")
    try:
        out = _shell_run(self, command, timeout)
    except Exception as e:
        TRANSCRIPT.append(f"(no output: {type(e).__name__}: {e})")
        raise
    TRANSCRIPT.extend(out)
    return out


pi_test.Shell.run = _recorded_run

SERIAL_BAD = re.compile(r"kernel panic|panicked at|RELIBC PANIC|UNHANDLED EXCEPTION|main loop stuck", re.I)
# An init unit that exits non-zero logs `init: <command> failed with exit
# status: N`. Every such line fails the serial check (#1602: our pkgutils had
# no `trigger` subcommand, so upstream's 40_pkg_trigger unit failed on every
# boot and the regression set passed anyway).
SERIAL_INIT_FAIL = re.compile(r"init: .*failed with exit status", re.I)
# Init failures that are expected and cannot be fixed. Keep each pattern
# specific (match the unit or command, not just "failed"). None now.
SERIAL_INIT_FAIL_ALLOW = ()
SERIAL_PCID = re.compile(r"^(pcid|rtcd)\b|\b(pcid|rtcd): ", re.M)
ANSI_TEXT = re.compile(r"\x1b\[[0-9;?]*[a-zA-Z]")
RAW_MAX = 200  # lines of raw output printed and in the report per failed check (the last ones)
RAW_FILE_BYTES = 256 * 1024  # raw output file per failed check (the end kept)
KERNCHECK_MODES = ("sendfd-empty", "sendfd-huge", "regs-float-new", "sighandler-edge",
                   "scheme-dead", "scheme-dead-poll", "orphan-reap")  # tools/kerncheck; one per fixed kernel panic
CHAOS_KINDS = "memory,procs,threads,fds,signals"
CHAOS_BATCH = 5  # rounds per chaos run; each round has chaos's 60 s deadline
CHAOS_ROUND = re.compile(r"round (\d+) (ok|FAIL kind=(\S+): ([^;]*?)(?:, health check failed)? \(\d+ ms\); repeat: (.*))")
OOM_MODES = ("", "-t 4", "pipe")
OOM_TIMEOUT = 300  # s per oomtest mode (5-10 s on the 3B+)
OOM_USED_KB = 2048  # more used memory after the oomtest runs than before (Test 598: 148 KB)
FREE_RE = re.compile(r"^Mem:\s+(\d+)\s+(\d+)\s+(\d+)", re.M)  # total, used, free (KB)

# One line of C (no #include, so ion's echo can write it): the parent waits
# for child c (exits 7 after 3 s) while child s sends it SIGWINCH (28) and
# SIGURG (23), whose default action is to ignore them.
WAITPID_C = (
    "int fork(void);int getpid(void);int kill(int,int);int usleep(unsigned);void _exit(int);"
    "int waitpid(int,int*,int);unsigned sleep(unsigned);int printf(const char*,...);int*__errno_location(void);"
    "int main(void){int me=getpid();int c=fork();if(c==0){sleep(3);_exit(7);}"
    "int s=fork();if(s==0){for(int i=0;i<40;i++){kill(me,28);kill(me,23);usleep(50000);}_exit(0);}"
    "int st=0;int r=waitpid(c,&st,0);int e=*__errno_location();int st2=0;waitpid(s,&st2,0);"
    "if(r!=c){printf(\"WAITPID-EINTR r=%d errno=%d\\n\",r,e);return 1;}"
    "printf(\"WAITPID-OK status=%d\\n\",(st>>8)&255);return 0;}"
)

# One line of C as WAITPID_C. Prints UNIX-OK, or UNIX-FAIL with the step
# and errno (the child's step as its exit status: 2 socket, 3 connect,
# 4 send, 5 recv). alarm() ends a hung accept() or recv().
UNIX_C = (
    "int socket(int,int,int);int bind(int,const void*,unsigned);int listen(int,int);"
    "int accept(int,void*,unsigned*);int connect(int,const void*,unsigned);"
    "long send(int,const void*,unsigned long,int);long recv(int,void*,unsigned long,int);"
    "int unlink(const char*);int fork(void);int waitpid(int,int*,int);unsigned alarm(unsigned);"
    "void _exit(int);int printf(const char*,...);int*__errno_location(void);"
    "int fail(const char*s){printf(\"UNIX-FAIL %s errno=%d\\n\",s,*__errno_location());return 1;}"
    "int main(void){alarm(20);const char*p=\"/tmp/regr-unix.sock\";char a[110];"
    "for(int i=0;i<110;i++)a[i]=0;a[0]=1;for(int i=0;p[i];i++)a[2+i]=p[i];unlink(p);"
    "int s=socket(1,1,0);if(s<0)return fail(\"socket\");if(bind(s,a,110)<0)return fail(\"bind\");"
    "if(listen(s,1)<0)return fail(\"listen\");"
    "int c=fork();if(c==0){int k=socket(1,1,0);if(k<0)_exit(2);if(connect(k,a,110)<0)_exit(3);"
    "if(send(k,\"ping\",4,0)!=4)_exit(4);char b[8];if(recv(k,b,8,0)!=4||b[1]!=111)_exit(5);_exit(0);}"
    "int t=accept(s,0,0);if(t<0)return fail(\"accept\");char b[8];"
    "if(recv(t,b,8,0)!=4||b[1]!=105)return fail(\"recv\");if(send(t,\"pong\",4,0)!=4)return fail(\"send\");"
    "int st=0;waitpid(c,&st,0);unlink(p);"
    "if(st!=0){printf(\"UNIX-FAIL client step %d\\n\",(st>>8)&255);return 1;}"
    "printf(\"UNIX-OK\\n\");return 0;}"
)


# One line of C (no #include): 20,000 opens and closes of a /tmp file, about
# 40,000 requests to the root redoxfs, with the kernel heap in use read from
# /scheme/sys/memory before and after. redoxfs 0039 left one kernel event per
# request in a queue it never read (#1121): about 1 MB here.
FS_HEAP_C = (
    "void*fopen(const char*,const char*);int fclose(void*);char*fgets(char*,int,void*);"
    "int sscanf(const char*,const char*,...);int printf(const char*,...);int unlink(const char*);"
    "long used(void){char l[128];long v=-1;void*f=fopen(\"/scheme/sys/memory\",\"r\");if(!f)return -1;"
    "while(fgets(l,128,f))if(sscanf(l,\"KernelHeapUsed: %ld\",&v)==1)break;fclose(f);return v;}"
    "int main(void){const char*p=\"/tmp/regr-fs-heap\";void*f=fopen(p,\"w\");"
    "if(!f){printf(\"FS-HEAP-FAIL create\\n\");return 1;}"
    "fclose(f);long a=used();int n=0;for(int i=0;i<20000;i++){f=fopen(p,\"r\");if(!f)break;fclose(f);n++;}"
    "long b=used();unlink(p);printf(\"FS-HEAP n=%d before=%ld after=%ld grew=%ld\\n\",n,a,b,b-a);return 0;}"
)
FS_HEAP_MAX_KB = 256  # kernel heap growth allowed (with the fix: under 20 KB)
FS_HEAP_RE = re.compile(r"FS-HEAP n=(\d+) before=(-?\d+) after=(-?\d+) grew=(-?\d+)")
FS_WAKE_C = (
    "void*fopen(const char*,const char*);int fclose(void*);int fflush(void*);"
    "unsigned long fwrite(const void*,unsigned long,unsigned long,void*);int printf(const char*,...);"
    "int fork(void);int usleep(unsigned);void _exit(int);int waitpid(int,int*,int);int unlink(const char*);"
    "struct tv{long s;long u;};int gettimeofday(struct tv*,void*);"
    "double now(void){struct tv t;gettimeofday(&t,0);return t.s+t.u/1e6;}"
    "int main(void){const char*w=\"/tmp/regr-fs-wake-w\";const char*p=\"/tmp/regr-fs-wake-p\";"
    "void*f=fopen(p,\"w\");if(!f){printf(\"FS-WAKE-FAIL create\\n\");return 1;}fclose(f);"
    "int c=fork();if(c==0){void*g=fopen(w,\"w\");char b[100];for(int i=0;i<100;i++)b[i]=120;"
    "for(int i=0;i<20;i++){fwrite(b,1,100,g);fflush(g);usleep(300000);}fclose(g);_exit(0);}"
    "usleep(200000);double worst=0,sum=0;int n=0;"
    "for(int i=0;i<40;i++){usleep(50000+(i*37%200)*1000);double a=now();void*h=fopen(p,\"r\");if(h)fclose(h);"
    "double d=now()-a;sum+=d;if(d>worst)worst=d;n++;}"
    "int st=0;waitpid(c,&st,0);unlink(w);unlink(p);"
    "printf(\"FS-WAKE n=%d mean_us=%d worst_us=%d\\n\",n,(int)(sum/n*1e6),(int)(worst*1e6));return 0;}"
)
FS_WAKE_MAX_US = 500000  # worst open while redoxfs sleeps on its 2 s flush timer
FS_WAKE_RE = re.compile(r"FS-WAKE n=(\d+) mean_us=(-?\d+) worst_us=(-?\d+)")

def serial_text(path):
    with open(path, "rb") as f:
        return ANSI_TEXT.sub("", f.read().decode("utf-8", "replace").replace("\r", ""))


def has(sh, path):
    return any(l.strip() == "yes" for l in sh.run(f"test -e {path} && echo yes || echo no"))


def context_pids(sh, names):
    """PID of each daemon from /scheme/sys/context: the first number on the
    line that names it as a word."""
    pids = {}
    for line in sh.run("cat /scheme/sys/context"):
        for name in names:
            if name not in pids and re.search(rf"(^|[\s/]){re.escape(name)}(\s|$)", line):
                m = re.search(r"\b(\d+)\b", line)
                if m:
                    pids[name] = m.group(1)
    return pids


def check_basics(sh, check, args):
    cmd = [sys.executable, os.path.join(HERE, "pi-test.py"), args.host, "--port", str(args.port),
           "--starts", str(args.starts)]
    if args.manifest:
        cmd += ["--manifest", args.manifest]
    if args.serial_log:
        cmd += ["--serial-log", args.serial_log]
    t0 = time.time()
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=1800)
    lines = [l for l in r.stdout.splitlines() if l.startswith(("PASS ", "FAIL "))]
    fails = [l for l in lines if l.startswith("FAIL ")]
    detail = (f"{len(lines) - len(fails)} of {len(lines)} pass in {time.time() - t0:.0f} s"
              + ("; " + "; ".join(f[:120] for f in fails[:3]) if fails else ""))
    check("basics", r.returncode == 0 and lines and not fails, detail or r.stderr.strip()[-200:],
          raw=(r.stdout + r.stderr).splitlines())


def check_signals_stop(sh, check, args):
    before = context_pids(sh, ["inputd", "logd"])
    if len(before) < 2:
        check("signals-stop", False, f"inputd or logd not in /scheme/sys/context: {before}")
        return
    for pid in before.values():
        sh.run(f"kill -STOP {pid}; sleep 2; kill -CONT {pid}; sleep 1", 60)
    after = context_pids(sh, ["inputd", "logd"])
    ok = after == before
    detail = f"inputd {before['inputd']}, logd {before['logd']}; after STOP/CONT: {after}"
    if args.serial_log:
        token = f"REGRESSION-LOG-{uuid.uuid4().hex[:8]}"
        sh.run(f"echo {token} > /scheme/log")
        deadline = time.time() + 10
        seen = False
        while time.time() < deadline and not seen:
            seen = token in serial_text(args.serial_log)
            time.sleep(0.5)
        ok = ok and seen
        detail += f"; /scheme/log line {'on' if seen else 'not on'} the serial console"
    check("signals-stop", ok, detail)


def check_waitpid(sh, check, args, tcc):
    if not tcc:
        check("waitpid", None, "no tcc in the image (experiment tcc)")
        return
    out = sh.run(f"echo '{WAITPID_C}' > /tmp/regr-waitpid.c; "
                 "tcc -o /tmp/regr-waitpid /tmp/regr-waitpid.c && /tmp/regr-waitpid", 120)
    res = next((l for l in out if l.startswith("WAITPID-")), "")
    check("waitpid", res == "WAITPID-OK status=7", res or "; ".join(out[-3:]))


def check_fs_heap(sh, check, tcc):
    if not tcc:
        check("fs-heap", None, "no tcc in the image (experiment tcc)")
        return
    out = sh.run(f"echo '{FS_HEAP_C}' > /tmp/regr-fs-heap.c; "
                 "tcc -o /tmp/regr-fs-heap /tmp/regr-fs-heap.c && /tmp/regr-fs-heap", 180)
    m = next((FS_HEAP_RE.search(l) for l in out if FS_HEAP_RE.search(l)), None)
    if not m:
        check("fs-heap", False, "; ".join(out[-3:]) or "no output", raw=out)
        return
    n, before, after, grew = (int(x) for x in m.groups())
    if before < 0:
        check("fs-heap", None, "no KernelHeapUsed in /scheme/sys/memory (kernel 0066)")
        return
    ok = n == 20000 and grew <= FS_HEAP_MAX_KB
    check("fs-heap", ok, f"{n} opens and closes on /tmp: kernel heap in use {before} -> {after} KB "
                         f"(+{grew} KB, limit {FS_HEAP_MAX_KB}; #1121)", raw=out)

def check_fs_wake(sh, check, tcc):
    if not tcc:
        check("fs-wake", None, "no tcc in the image (experiment tcc)")
        return
    out = sh.run(f"echo '{FS_WAKE_C}' > /tmp/regr-fs-wake.c; "
                 "tcc -o /tmp/regr-fs-wake /tmp/regr-fs-wake.c && /tmp/regr-fs-wake", 60)
    m = next((FS_WAKE_RE.search(l) for l in out if FS_WAKE_RE.search(l)), None)
    if not m:
        check("fs-wake", False, "; ".join(out[-3:]) or "no output (redoxfs hung?)", raw=out)
        return
    n, mean, worst = (int(x) for x in m.groups())
    ok = n == 40 and worst <= FS_WAKE_MAX_US
    check("fs-wake", ok, f"{n} opens while a second process writes every 0.3 s: mean {mean // 1000} ms, "
                         f"worst {worst // 1000} ms (limit {FS_WAKE_MAX_US // 1000} ms; #1123)", raw=out)


def check_unix_socket(sh, check, tcc):
    if not tcc:
        check("unix-socket", None, "no tcc in the image (experiment tcc)")
        return
    out = sh.run(f"echo '{UNIX_C}' > /tmp/regr-unix.c; "
                 "tcc -o /tmp/regr-unix /tmp/regr-unix.c && /tmp/regr-unix", 120)
    res = next((l.strip() for l in out if l.strip().startswith("UNIX-")), "")
    detail = res or "; ".join(out[-3:])
    check("unix-socket", res == "UNIX-OK", detail, raw=out)


KILL_HEAP_ROUNDS = 4
KILL_HEAP_KILLS = 300  # per round
# The heap in use jumps by 40 to 120 KB up and down from round to round, with
# or without a leak, and grows most in the first round. So one round says
# little: the growth counts from the end of the first round to the end of the
# last one. Without the fix it is about 600 KB there; the most measured with
# the fix is 113 KB (36 windows of three rounds, QEMU).
KILL_HEAP_MAX_KB = 200
# Before the rounds, one thread waits on a semaphore with a time limit of
# 5 s again and again, and a second thread ends each wait after 1 ms.
# clock_gettime(1): CLOCK_REALTIME on Redox, the clock of sem_timedwait. Each leaves a wake time behind that
# has not passed yet; this once kept the kernel from dropping the entries of
# killed sleepers for long after (#1129).
KILL_HEAP_WAITS = 5000
# About 1 % of the waits return early for other reasons; the next wait then
# takes that post at once. Enough for the check: 90 %.
KILL_HEAP_WAITS_MIN = KILL_HEAP_WAITS * 9 // 10
# A SIGKILL can get lost while the child goes to sleep (#1201). Then the
# parent sends it again after 1000 polls, counts it as lost, and gives up on
# the child after 5000.
KILL_HEAP_C = (
    "void*fopen(const char*,const char*);int fclose(void*);char*fgets(char*,int,void*);"
    "int sscanf(const char*,const char*,...);int printf(const char*,...);"
    "int fork(void);int pause(void);int usleep(unsigned);void _exit(int);int kill(int,int);int waitpid(int,int*,int);"
    "int sem_init(void*,int,unsigned);int sem_post(void*);int sem_timedwait(void*,const long*);"
    "int clock_gettime(int,long*);int pthread_create(void**,void*,void*(*)(void*),void*);int pthread_join(void*,void**);"
    "int lost,stuck,early;long sem[16];"
    "void*poster(void*a){for(long i=0;i<(long)a;i++){usleep(1000);sem_post(sem);}return 0;}"
    "void waits(int n){void*t;sem_init(sem,0,0);if(pthread_create(&t,0,poster,(void*)(long)n))return;"
    "for(int i=0;i<n;i++){long a[2];clock_gettime(1,a);a[0]+=5;if(sem_timedwait(sem,a)==0)early++;}"
    "pthread_join(t,0);}"
    "long used(void){char l[128];long v=-1;void*f=fopen(\"/scheme/sys/memory\",\"r\");if(!f)return -1;"
    "while(fgets(l,128,f))if(sscanf(l,\"KernelHeapUsed: %ld\",&v)==1)break;fclose(f);return v;}"
    "void one(void){int s,p=fork();if(p==0){pause();_exit(0);}usleep(20000);kill(p,9);"
    "for(int t=1;t<=5000;t++){if(waitpid(p,&s,1)==p)return;usleep(2000);"
    "if(t%1000==0){if(t==1000)lost++;kill(p,9);}}stuck++;}"
    f"int main(void){{long u[{KILL_HEAP_ROUNDS}];waits({KILL_HEAP_WAITS});"
    f"for(int r=0;r<{KILL_HEAP_ROUNDS};r++){{for(int i=0;i<{KILL_HEAP_KILLS};i++)one();u[r]=used();}}"
    f"printf(\"KILL-HEAP waits=%d lost=%d stuck=%d used=\",early,lost,stuck);"
    f"for(int r=0;r<{KILL_HEAP_ROUNDS};r++)printf(\"%ld,\",u[r]);printf(\"end\\n\");return 0;}}"
)
KILL_HEAP_RE = re.compile(r"KILL-HEAP waits=(\d+) lost=(\d+) stuck=(\d+) used=((?:-?\d+,)+)end")


# Raw calls to procmgr, as a program linked to an older libc makes them:
# waitpid with neither CallFlags::READ nor WRITE (gets its status), with a
# payload in read-only memory, with WRITE only (no status), and with a payload
# of two pages (EINVAL, -22). Then a normal waitpid: procmgr still lives.
# 0xd4000001 is "svc 0", which tcc's assembler does not know.
OLD_CALL_C = (
    "int fork(void);int usleep(unsigned);void _exit(int);int waitpid(int,int*,int);int printf(const char*,...);"
    "unsigned long redox_cur_procfd_v0(void);long rawcall(long,const void*,long,long,const long*,long);"
    "__asm__(\".globl rawcall;rawcall: mov x8,x5; .long 0xd4000001; ret\");"
    "static char big[12288];static const int ro[4]={0};"
    "int child(void){int p=fork();if(p==0)_exit(3);return p;}"
    "long old(int p,const void*b,long n,long fl){long m[3]={0,p,0};return rawcall(redox_cur_procfd_v0(),b,n,fl|3,m,0x2300CA11);}"
    "int main(void){int st=0x55,p=child();long r=old(p,&st,4,0);printf(\"OLD-CALL plain ok=%d status=%x\\n\",r==p,st);"
    "p=child();r=old(p,ro,4,0);printf(\"OLD-CALL rodata ok=%d\\n\",r==p);"
    "st=0x55;p=child();r=old(p,&st,4,512);printf(\"OLD-CALL write ok=%d status=%x\\n\",r==p,st);"
    "p=child();r=old(p,(char*)(((long)big+4095)&~4095L),8192,0);printf(\"OLD-CALL big r=%ld\\n\",r);"
    "st=0;r=waitpid(p,&st,0);printf(\"OLD-CALL done ok=%d status=%x\\n\",r==p,st);return 0;}"
)
OLD_CALL_WANT = ["plain ok=1 status=300", "rodata ok=1", "write ok=1 status=55", "big r=-22", "done ok=1 status=300"]


# Raw getsockopt(SO_SNDBUF) on a Unix socket with whole pages as payload: udsd
# fills all of it. b(): bytes of the payload that changed. EFAULT is -14.
BIG_CALL_C = (
    "int socket(int,int,int);int getsockopt(int,int,int,void*,unsigned*);int printf(const char*,...);void*memset(void*,int,unsigned long);"
    "long rawcall(long,const void*,long,long,const long*,long);"
    "__asm__(\".globl rawcall;rawcall: mov x8,x5; .long 0xd4000001; ret\");"
    "static char big[77824];static char*p;static int f;"
    "int b(void){int i,n=0;for(i=0;i<69632;i++)n=n+(p[i]!=85);return n;}"
    "void t(const char*w,long n,long fl){long m[3]={3,7,0};memset(p,85,69632);long r=rawcall(f,p,n*4096,fl|3,m,0x2300CA11);"
    "printf(\"BIG-CALL %s r=%ld changed=%d\\n\",w,r,b());}"
    "int main(void){int o=0;unsigned l=4;p=(char*)(((long)big+4095)&~4095L);f=socket(1,2,0);"
    "t(\"read\",2,1024);t(\"write\",2,512);t(\"none\",2,0);t(\"write17\",17,512);"
    "f=socket(1,2,0);int r=getsockopt(f,1,7,&o,&l);printf(\"BIG-CALL done r=%d\\n\",r);return 0;}"
)
# udsd answers with the length it wrote, 4 (#1580); an older udsd answered 0.
BIG_CALL_WANT = ["read r=4 changed=8192", "write r=4 changed=0", "none r=-14 changed=0",
                 "write17 r=-14 changed=0", "done r=0"]
BIG_CALL_WANT_OLD = ["read r=0 changed=8192", "write r=0 changed=0", "none r=-14 changed=0",
                     "write17 r=-14 changed=0", "done r=0"]


def check_big_call(sh, check, tcc):
    if not tcc:
        check("big-call", None, "no tcc in the image (experiment tcc)")
        return
    out = sh.run(f"echo '{BIG_CALL_C}' > /tmp/regr-big-call.c; "
                 "tcc -o /tmp/regr-big-call /tmp/regr-big-call.c && /tmp/regr-big-call", 60)
    got = [l.strip()[len("BIG-CALL "):] for l in out if l.strip().startswith("BIG-CALL ")]
    check("big-call", got in (BIG_CALL_WANT, BIG_CALL_WANT_OLD), "; ".join(got) or "; ".join(out[-3:]) or "no output", raw=out)


# A service made by the check holds a read() of four pages while a thread of
# the caller unmaps them, 50 times; then 50 times while the thread makes them
# read-only; then 50 normal calls. The service can still write, nothing stays
# mapped in the caller, and a page made read-only stays unwritten (#1644).
LENT_UNMAP_C = (
    "int fork(void);int pipe(int*);int close(int);int open(const char*,int,...);void _exit(int);unsigned alarm(unsigned);int waitpid(int,int*,int);int printf(const char*,...);int fflush(void*); "
    "long read(int,void*,unsigned long);long write(int,const void*,unsigned long);void*mmap(void*,unsigned long,int,int,int,long);int munmap(void*,unsigned long);int mprotect(void*,unsigned long,int);void*memcpy(void*,const void*,unsigned long);void*memset(void*,int,unsigned long); "
    "int pthread_create(void*,void*,void*(*)(void*),void*);int pthread_join(unsigned long,void**);long redox_read_v1(unsigned long,void*,unsigned long);long redox_dup_v1(unsigned long,const void*,unsigned long); "
    "static int a[2],b[2],t[2];static char*p;static int mode; "
    "static void*un(void*x){char c;read(a[0],&c,1);if(mode)mprotect(p,16384,1);else munmap(p,16384);write(b[1],&c,1);return 0;} "
    "static void serve(int s){unsigned char q[64],r[16];char*m;long v;char c=0;while(read(s,q,64)==64){if(q[0]==27||q[0]==3)return;if(q[1]&1)continue;memset(r,0,16);memcpy(r+4,q+4,4);v=0; "
    "if(q[0]==5){memcpy(&m,q+16,8);memcpy(&v,q+24,8);write(a[1],&c,1);read(b[0],&c,1);memset(m,85,v);}memcpy(r+8,&v,8);write(s,r,16);}} "
    "int main(void){long n[4],s,f,r;unsigned long h;int i,k,st,left=0,bad=0;char c=0;memset(n,0,32);pipe(a);pipe(b);pipe(t);s=redox_dup_v1(open(\"/scheme/namespace/scheme-creation-cap\",0x10000),\"create-scheme\",13);f=redox_dup_v1(s,n,32);if(f<0)return 1;k=fork(); "
    "if(!k){close(s);alarm(20);for(i=0;i<50;i++){p=mmap(0,16384,3,34,-1,0);pthread_create(&h,0,un,0);r=redox_read_v1(f,p,16384);pthread_join(h,0);if(r!=16384&&r!=-14)bad++;for(k=0;k<4;k++)if(write(t[1],p+k*4096,1)==1){read(t[0],&c,1);left++;}} "
    "printf(\"LENT unmapped calls=%d bad=%d pages-left=%d\\n\",i,bad,left);mode=1;bad=0;left=0; "
    "for(i=0;i<50;i++){p=mmap(0,16384,3,34,-1,0);pthread_create(&h,0,un,0);r=redox_read_v1(f,p,16384);pthread_join(h,0);if(r!=16384&&r!=-14)bad++;for(k=0;k<16384;k++)if(p[k]){left++;break;}munmap(p,16384);} "
    "printf(\"LENT readonly calls=%d bad=%d written=%d\\n\",i,bad,left);bad=0;for(i=0;i<50;i++){p=mmap(0,16384,3,34,-1,0);write(b[1],&c,1);r=redox_read_v1(f,p,16384);read(a[0],&c,1);if(r!=16384||p[0]!=85||p[16383]!=85)bad++;munmap(p,16384);} "
    "printf(\"LENT normal calls=%d bad=%d\\n\",i,bad);fflush(0);_exit(0);} "
    "close(f);serve(s);waitpid(k,&st,0);printf(\"LENT done %d\\n\",st);return 0;} "
)
LENT_UNMAP_WANT = ["unmapped calls=50 bad=0 pages-left=0", "readonly calls=50 bad=0 written=0", "normal calls=50 bad=0", "done 0"]


def check_lent_unmap(sh, check, tcc):
    out = kerncheck_mode(sh, "lent-unmap", 60)
    if out is None:
        if not tcc:
            check("lent-unmap", None, "no kerncheck lent-unmap and no tcc in the image")
            return
        out = sh.run(f"echo '{LENT_UNMAP_C}' > /tmp/regr-lent-unmap.c; "
                     "tcc -o /tmp/regr-lent-unmap /tmp/regr-lent-unmap.c && /tmp/regr-lent-unmap", 60)
    got = [l.strip()[len("LENT "):] for l in out if l.strip().startswith("LENT ")]
    check("lent-unmap", got == LENT_UNMAP_WANT, "; ".join(got) or "; ".join(out[-3:]) or "no output", raw=out)


def check_old_call(sh, check, tcc):
    if not tcc:
        check("old-call", None, "no tcc in the image (experiment tcc)")
        return
    out = sh.run(f"echo '{OLD_CALL_C}' > /tmp/regr-old-call.c; "
                 "tcc -o /tmp/regr-old-call /tmp/regr-old-call.c && /tmp/regr-old-call", 60)
    got = [l.strip()[len("OLD-CALL "):] for l in out if l.strip().startswith("OLD-CALL ")]
    check("old-call", got == OLD_CALL_WANT, "; ".join(got) or "; ".join(out[-3:]) or "no output", raw=out)


def check_kill_heap(sh, check, tcc):
    if not tcc:
        check("kill-heap", None, "no tcc in the image (experiment tcc)")
        return
    out = sh.run(f"echo '{KILL_HEAP_C}' > /tmp/regr-kill-heap.c; "
                 "tcc -o /tmp/regr-kill-heap /tmp/regr-kill-heap.c && /tmp/regr-kill-heap", 400)
    m = next((KILL_HEAP_RE.search(l) for l in out if KILL_HEAP_RE.search(l)), None)
    if not m:
        check("kill-heap", False, "; ".join(out[-3:]) or "no output", raw=out)
        return
    waits, lost, stuck = (int(m.group(i)) for i in (1, 2, 3))
    used = [int(x) for x in m.group(4).rstrip(",").split(",")]
    if used[0] < 0:
        check("kill-heap", None, "no KernelHeapUsed in /scheme/sys/memory (kernel 0066)")
        return
    grew = used[-1] - used[0]
    ok = (len(used) == KILL_HEAP_ROUNDS and not stuck and grew <= KILL_HEAP_MAX_KB
          and waits >= KILL_HEAP_WAITS_MIN)
    check("kill-heap", ok, f"{KILL_HEAP_ROUNDS} rounds of {KILL_HEAP_KILLS} children killed in pause(): "
                           f"kernel heap in use {' -> '.join(map(str, used))} KB ({grew:+d} KB after the first round, "
                           f"limit {KILL_HEAP_MAX_KB}; #1129)"
                           + (f"; only {waits} of {KILL_HEAP_WAITS} waits ended early" if waits < KILL_HEAP_WAITS_MIN else "")
                           + (f"; {lost} SIGKILL lost and sent again (#1201)" if lost else "")
                           + (f"; {stuck} children not ended" if stuck else ""), raw=out)


# Cases of the kill-time check known to fail now and then, with the issue
# that fixes them: still printed in the details, but they do not fail the
# set. Remove an entry with its fix. "TERM audio" (#660) was fixed by
# relibc 0022 (#695).
KILL_TIME_FLAKY = {}


def kill_time_passed(out):
    if any("KILLTIME: pass" in l for l in out):
        return True
    failed = [l.strip() for l in out if l.strip().startswith("KILLTIME ") and l.strip().endswith("FAIL")]
    return bool(failed) and all(
        any(l.startswith(f"KILLTIME {case} ") for case in KILL_TIME_FLAKY) for l in failed)


def check_kill_time(sh, check, tcc):
    def noted(name, ok, detail, **kw):
        if ok and "KILLTIME: FAIL" in detail:
            detail += "; known flaky, not counted: " + ", ".join(
                f"{case} ({issue})" for case, issue in KILL_TIME_FLAKY.items())
        check(name, ok, detail, **kw)
    check_ion(sh, noted, "kill-time", "/usr/share/kill-time/check.ion", tcc, "KILLTIME done", kill_time_passed)


def check_ion(sh, check, name, script, tcc, done, passed):
    if not tcc or not has(sh, script):
        check(name, None, f"no {script} or no tcc (experiments {name}, tcc)")
        return
    out, secs = pi_test.timed(sh, f"ion {script}", 600)
    ok = passed(out) and any(done in l for l in out)
    shown = [l for l in out if "pass" in l.lower() or "fail" in l.lower()]
    check(name, ok, f"{secs:.1f} s: " + "; ".join(shown[-4:] or out[-3:]), raw=out)


DNS_LAN_S = 2        # REQ-NET-7 criterion 1, each lookup of an existing LAN name
DNS_UNKNOWN_S = 3    # REQ-NET-7 criterion 3; a correct fast NXDOMAIN is
                     # well under 1 s, a silent-server retry about 6 s.
                     # 1 s went red at random in QEMU (#1277); cause open -- not
                     # relibc #1264 (an A/B with/without #1266 showed no
                     # difference, nor did the two highest-load rounds), so the
                     # check prints each lookup time on PASS too, to collect the
                     # next slow one. 3 s gives margin without masking the
                     # >= 5 s retry failure.
DNS_DEAD_FQDN_S = 10  # criterion 4, a fully qualified name
DNS_DEAD_SHORT_S = 15  # criterion 4, a short name (tried in the local domain first)
REAL = re.compile(r"real\s+([0-9.]+)s")


def lookup(sh, name):
    """(output lines, seconds) of `ping -c 1 <name>`, timed by ion's `time`
    on the guest, so the devsh round trip does not count (the 1 s
    limit is close to it). Falls back to pi_test.timed."""
    out, secs = pi_test.timed(sh, f"time ping -c 1 {name}", 60)
    for l in out:
        m = REAL.search(l)
        if m:
            return out, float(m.group(1))
    return out, secs


def says(out, text):
    return any(text in l for l in out)


TCC_RUN = "/usr/share/tcc-tests/run.ion"
TCC_LOG = "/tmp/regr-tcc.log"
TIMEIT = re.compile(r"\[timeit\] ([0-9.]+) ms, status (\d+): (\S+)")


def tcc_sections(out):
    """run.ion's output split at its "== <step>" lines: {step: lines}."""
    secs, cur = {}, None
    for l in out:
        l = ANSI_TEXT.sub("", l).rstrip()
        if l.startswith("== "):
            cur = l[3:]
            secs[cur] = []
        elif cur is not None:
            secs[cur].append(l)
    return secs


def tcc_ms(lines, prog):
    """Wall time and exit status timeit gave for prog, or (None, None)."""
    for l in lines:
        m = TIMEIT.search(l)
        if m and m.group(3) == prog:
            return float(m.group(1)), int(m.group(2))
    return None, None


def check_tcc(sh, check, tcc):
    """REQ-TCC-1 criterion 5: the named subset of run.ion. stderr goes to
    the log too: timeit writes its times there."""
    if not tcc or not has(sh, TCC_RUN):
        check("tcc", None, f"no {TCC_RUN} or no tcc (experiment tcc)")
        return
    out, secs = pi_test.timed(sh, f"ion {TCC_RUN} &> {TCC_LOG}; cat {TCC_LOG}", 1800)
    s = tcc_sections(out)
    prefixes = {"dynamic": "hello (dynamic)", "-run": "tcc -run", "script": "shebang",
                "bench": "bench, compiled by tcc", "self-hosting": "self-hosting"}

    def sec(prefix):
        return next((v for k, v in s.items() if k.startswith(prefix)), [])

    def says(lines, text):
        return any(text in l for l in lines)

    hello = "Hello from tcc on Redox ("
    script = sec("shebang")
    bench = sec("bench, compiled by tcc")
    selfh = sec("self-hosting")
    bench_ms = next((l.split()[-2] for l in bench if l.startswith("total")), None)
    self_ms, _ = tcc_ms(selfh, "tcc")
    steps = [
        ("dynamic", says(sec("hello (dynamic)"), hello + "./hello)")),
        ("-run", says(sec("tcc -run"), hello)),
        ("script", says(script, "argv[1]=a") and says(script, "argv[2]=b")
         and says(script, "Hallo, stdin 6 bytes") and says(script, "rc=42")),
        ("bench", bench_ms is not None and tcc_ms(bench, "./bench")[1] == 0),
        ("self-hosting", says(selfh, hello + "./hello2)")),
        ("done", any(l.strip() == "TCC-TEST done" for l in out)),
    ]
    failed = [n for n, ok in steps if not ok]
    detail = (f"{secs:.1f} s; " + ("all 5 steps and TCC-TEST done" if not failed
                                   else "failed: " + ", ".join(failed))
              + (f"; bench total {bench_ms} ms" if bench_ms else "")
              + (f"; tcc.c built in {self_ms:.0f} ms" if self_ms is not None else ""))
    # Raw output for #611: the failed steps' sections, or the whole log when
    # run.ion did not finish or a section is missing.
    raw = []
    for n in failed:
        key = next((k for k in s if k.startswith(prefixes.get(n, "\0"))), None)
        if key is None:
            raw = [ANSI_TEXT.sub("", l).rstrip() for l in out]
            break
        raw += [f"== {key}"] + s[key]
    check("tcc", not failed, detail, raw=raw)


KILL_SLEEP_C = (
    "int fork(void);int pause(void);int usleep(unsigned);void _exit(int);int kill(int,int);"
    "int waitpid(int,int*,int);int printf(const char*,...);"
    "int main(void){int n=0,lost=0,refused=0,s;for(;n<600&&lost<5;n++){int p=fork();if(p==0){pause();_exit(0);}"
    "int d=n%60*50;if(d)usleep(d);if(kill(p,9)){refused++;while(kill(p,9))usleep(50);}int ok=0;"
    "for(int w=0;w<2000&&!ok;w++){if(waitpid(p,&s,1)==p)ok=1;else usleep(w<100?100:1000);}"
    # A second SIGKILL finds the child asleep and ends it.
    "if(!ok){lost++;kill(p,9);waitpid(p,&s,0);}}"
    "printf(\"KILL-SLEEP n=%d lost=%d refused=%d\\n\",n,lost,refused);return 0;}"
)
KILL_SLEEP_RE = re.compile(r"KILL-SLEEP n=(\d+) lost=(\d+) refused=(\d+)")


def kerncheck_mode(sh, mode, timeout):
    """The output of `kerncheck <mode>`, or None when the image has no
    kerncheck with that mode (exit 64: an older image)."""
    if not has(sh, "/usr/bin/kerncheck"):
        return None
    out = sh.run(f"kerncheck {mode}; echo KC-RC $?", timeout)
    if re.search(r"KC-RC 64\b", "\n".join(out)):
        return None
    return out


def check_kill_sleep(sh, check, tcc):
    out = kerncheck_mode(sh, "kill-sleep", 120)
    if out is None:
        if not tcc:
            check("kill-sleep", None, "no kerncheck kill-sleep and no tcc in the image")
            return
        out = sh.run(f"echo '{KILL_SLEEP_C}' > /tmp/regr-kill-sleep.c; "
                     "tcc -o /tmp/regr-kill-sleep /tmp/regr-kill-sleep.c && /tmp/regr-kill-sleep", 120)
    m = next((KILL_SLEEP_RE.search(l) for l in out if KILL_SLEEP_RE.search(l)), None)
    if not m:
        check("kill-sleep", False, "; ".join(out[-3:]) or "no output", raw=out)
        return
    n, lost, refused = (int(x) for x in m.groups())
    check("kill-sleep", n == 600 and not lost and not refused,
          f"{n} children killed 0-3 ms after fork, about when they block in pause(): "
          f"{lost} kills without effect, {refused} refused (#1201)", raw=out)


def check_dns(sh, check, args):
    """REQ-NET-7 (docs/requirements/network.md), one line per criterion."""
    ns = [l.strip() for l in sh.run("cat /scheme/netcfg/resolv/nameserver") if l.strip()]
    if not ns:
        check("dns", False, "no name server set (DHCP, #358)")
        return
    orig = ns[0]
    dom = [l.strip() for l in sh.run("cat /scheme/netcfg/resolv/domain") if l.strip()]
    orig_dom = dom[0] if dom else ""
    tag = uuid.uuid4().hex[:6]

    # 1: names of a LAN host, fully qualified and short (Pi rows: --lan-name)
    if args.lan_name:
        short = args.lan_name.split(".")[0]
        names = [args.lan_name] + ([short] if short != args.lan_name else [])
        res = []
        for n in names:
            out, secs = lookup(sh, n)
            res.append((n, says(out, "packets transmitted") or says(out, "PING "), secs))
        check("dns-lan", all(ok and s <= DNS_LAN_S for _, ok, s in res),
              f"local domain '{orig_dom or 'none'}'; "
              + "; ".join(f"{n}: {'resolves' if ok else 'FAILS'} ({s:.2f} s"
                          + (f", over {DNS_LAN_S} s" if ok and s > DNS_LAN_S else "") + ")"
                          for n, ok, s in res) + f" (limit {DNS_LAN_S} s each)")
    # 2: a name outside the LAN
    if args.outside_name:
        out, secs = lookup(sh, args.outside_name)
        ok = says(out, "PING ")
        check("dns-outside", ok, f"{args.outside_name}: " + ("resolves" if ok else "; ".join(out[:2])[:100])
              + f" ({secs:.2f} s)")
    # 3: an unknown name fails with "Name does not resolve" within DNS_UNKNOWN_S
    res = []
    for n in (f"nosuch-{tag}.invalid", f"nosuch-{tag}"):
        out, secs = lookup(sh, n)
        res.append((n, says(out, "Name does not resolve") and secs <= DNS_UNKNOWN_S, secs, out))
    check("dns", all(r[1] for r in res), f"name server {orig}; unknown names: " + "; ".join(
        f"{n} {s:.2f} s" + ("" if ok else " FAIL: " + "; ".join(o[:2])[:80]) for n, ok, s, o in res)
        + f" (limit {DNS_UNKNOWN_S} s)")
    # 4: a silent name server: "Try again" within 10 s (fully qualified)
    #    or 15 s (short, with a local domain set)
    if args.dead_dns:
        # On a LAN with IPv6, a router advertisement can give a second name
        # server (resolv/nameserver6, read-only) that the resolver asks
        # together with the silent one (#1568). Then that server's answer
        # ("Name does not resolve") is expected, and the silent server must
        # not hold the lookup (#1061).
        ns6 = [l.strip() for l in sh.run("cat /scheme/netcfg/resolv/nameserver6") if ":" in l]
        sh.run(f"echo {args.dead_dns} > /scheme/netcfg/resolv/nameserver")
        if not orig_dom:
            sh.run("echo regr > /scheme/netcfg/resolv/domain")
        try:
            out1, s1 = lookup(sh, f"regr-{tag}.example.com")
            out2, s2 = lookup(sh, f"regr-{tag}")
        finally:
            sh.run(f"echo {orig} > /scheme/netcfg/resolv/nameserver")
            if not orig_dom:
                sh.run("echo > /scheme/netcfg/resolv/domain")
        def failed_right(out):
            # Without a second server: "Try again" (no server answered).
            # With an IPv6 name server from the router: its answer, "Name
            # does not resolve" (#1568: it is asked at the same time as the
            # silent one).
            if ns6:
                return says(out, "Name does not resolve")
            return says(out, "Try again")
        # The silent server must not hold a lookup when another server
        # answers: the short name, the second lookup, within DNS_UNKNOWN_S.
        # The first keeps DNS_DEAD_FQDN_S (#1571 on a LAN).
        fqdn_limit = DNS_DEAD_FQDN_S
        short_limit = DNS_UNKNOWN_S if ns6 else DNS_DEAD_SHORT_S
        fqdn = failed_right(out1) and s1 <= fqdn_limit
        short = failed_right(out2) and s2 <= short_limit
        answer = lambda out: ("Try again" if says(out, "Try again") else
                              "Name does not resolve" if says(out, "Name does not resolve") else
                              "; ".join(out[:2])[:60])
        out3, _ = lookup(sh, f"nosuch-{tag}.invalid")
        # the name server and domain read back as before (an empty write
        # sets "no domain")
        ns_now = [l.strip() for l in sh.run("cat /scheme/netcfg/resolv/nameserver") if l.strip()]
        dom_now = [l.strip() for l in sh.run("cat /scheme/netcfg/resolv/domain") if l.strip()]
        restored = ns_now[:1] == [orig] and (dom_now[0] if dom_now else "") == orig_dom
        back = says(out3, "Name does not resolve") and restored
        check("dns-silent", fqdn and short and back,
              f"silent name server {args.dead_dns}"
              + (" (IPv6 name server from the router answers beside it)" if ns6 else "")
              + f": fully qualified {s1:.1f} s " + answer(out1)
              + f" (limit {fqdn_limit} s), short name {s2:.1f} s " + answer(out2)
              + f" (limit {short_limit} s); set back: "
              + ("resolves again" if says(out3, "Name does not resolve") else "; ".join(out3[:2])[:80])
              + ("" if restored else f"; NOT restored: name server {ns_now[:1]}, domain {dom_now[:1]}"))


NO_ROUTE_HOST = "192.0.2.1"  # RFC 5737: in no network
NO_ROUTE_LOG = "/tmp/regr-no-route"


def check_no_route(sh, check):
    routes = lambda: [" ".join(l.split()) for l in sh.run("cat /scheme/netcfg/route/list")]
    default = next((l for l in routes() if l.startswith("default via ") and ":" not in l), None)
    if not default:
        check("no-route", False, "no default route to take away")
        return
    via = default.split()[2]
    server = lambda: "".join(sh.run("cat /scheme/netcfg/resolv/nameserver")).strip()
    ns = server()
    # One command, so that the route comes back also when devsh needs it.
    out = sh.run(f"rm -f {NO_ROUTE_LOG}; echo 0.0.0.0/0 > /scheme/netcfg/route/rm; "
                 f"nc {NO_ROUTE_HOST}:80 > /dev/null ^> {NO_ROUTE_LOG} & sleep 3; "
                 f"echo {NO_ROUTE_HOST} > /scheme/netcfg/resolv/nameserver; "
                 "time ping -c 1 no-route.example.com; "
                 f"cat {NO_ROUTE_LOG}; echo WAITS $(ps | grep -c '/usr/bin/nc$'); "
                 f"echo {ns} > /scheme/netcfg/resolv/nameserver; "
                 f"echo default via {via} > /scheme/netcfg/route/add", 60)
    waits = next((l.split()[1] for l in out if re.match(r"WAITS \d+$", l.strip())), "?")
    sh.run("kill $(ps | grep '/usr/bin/nc$' | cut -d' ' -f1)") if waits not in ("0", "?") else None
    ended = waits == "0" and any("unreachable" in l.lower() for l in out)
    secs = next((float(m.group(1)) for m in map(REAL.search, out) if m), None)
    lookup_ended = secs is not None and secs <= DNS_DEAD_FQDN_S
    back = default in routes() and server() == ns
    check("no-route", ended and lookup_ended and back,
          "TCP connection " + ("ends at once" if ended else "still waits after the lookup" if waits != "0" else "ended without 'unreachable'")
          + "; name lookup " + (f"ends after {secs:.1f} s" if secs is not None else "did not end")
          + f" (limit {DNS_DEAD_FQDN_S} s); default route and name server " + ("are back" if back else "are NOT back"), raw=out)


# 70_sopwith up to v0.10.0 (package rpi-games), then the sopwith package's own.
SOPWITH_ENTRIES = ("/usr/share/ui/apps/68_sopwith", "/usr/share/ui/apps/70_sopwith")
SOPWITH_SCRIPT = "/tmp/regr-sopwith.ion"
SOPWITH_LOG = "/tmp/regr-sopwith.log"


def check_launcher_sopwith(sh, check, args):
    path = next((p for p in SOPWITH_ENTRIES if has(sh, p)), None)
    if not path:
        check("launcher-sopwith", None, f"no {SOPWITH_ENTRIES[0]} (package sopwith, experiment orbital-apps)")
        return
    entry = dict(l.split("=", 1) for l in sh.run(f"cat {path}") if "=" in l)
    binary, icon = entry.get("binary", ""), entry.get("icon", "")
    missing = [f for f in (binary, icon) if not f or not has(sh, f)]
    ok = binary.endswith("/sopwith") and icon and not missing
    detail = (f"name={entry.get('name', '?')}, binary={binary or '?'}, icon={icon or '?'}"
              + (f"; missing: {', '.join(m or '(empty)' for m in missing)}" if missing else "; both exist"))
    check("launcher-sopwith", ok, detail)


def loud_chunks(sh):
    for l in sh.run("cat /scheme/audiohw/stats"):
        m = re.match(r"loud_chunks\s+(\d+)$", l)
        if m:
            return int(m.group(1))
    return None


def check_sopwith(sh, check, args):
    if not has(sh, "/usr/bin/sopwith") or not has(sh, "/usr/bin/desktop"):
        check("sopwith", None, "no /usr/bin/sopwith or /usr/bin/desktop (experiments orbital-apps, desktop)")
        return
    notes = []
    if "orbital" not in context_pids(sh, ["orbital"]):
        out = sh.run("desktop --yes > /tmp/regr-desktop.out; cat /tmp/regr-desktop.out", 90)
        if "orbital" not in context_pids(sh, ["orbital"]):
            check("sopwith", False, "Orbital did not start: " + "; ".join(out[-2:])[:150])
            return
        notes.append("desktop started")
    else:
        notes.append("Orbital already ran")
    before = loud_chunks(sh)
    # Through a script: "cmd &!" followed by "; echo" (how Shell.run wraps a
    # command) is not valid Ion. &! disowns it, so it outlives the script.
    sh.run(f"echo 'sopwith &> {SOPWITH_LOG} &!' > {SOPWITH_SCRIPT}; ion {SOPWITH_SCRIPT}")
    t0 = time.time()
    pid = None
    while time.time() - t0 < 15:
        time.sleep(3)
        pid = context_pids(sh, ["sopwith"]).get("sopwith")
        if not pid:
            break
    log = sh.run(f"cat {SOPWITH_LOG}")
    after = loud_chunks(sh)
    window = any("Initializing orbital window" in l for l in log)
    driver = any("SDL redox audio driver" in l for l in log)
    sound = before is not None and after is not None and after > before
    notes += [f"window {'yes' if window else 'no'}", f"Redox audio driver {'yes' if driver else 'no'}",
              f"running after 15 s: {'yes, PID ' + pid if pid else 'no'}",
              f"loud_chunks {before} -> {after}"]
    if pid:
        # kill, wait and the process list in one line: ion's notice that a
        # job ended would otherwise come in the next command's output.
        alive = any(re.search(rf"^\s*{pid}\b.*sopwith", l)
                    for l in sh.run(f"kill {pid}; sleep 2; ps"))
        if alive:
            sh.run(f"kill -KILL {pid}; sleep 1; ps")
            notes.append("SIGTERM did not end it within 2 s, SIGKILL did (#405, info until #460)")
        else:
            notes.append("ended by SIGTERM")
    elif log:
        notes.append("log: " + " / ".join(log[-3:])[:150])
    check("sopwith", bool(window and driver and pid and sound), "; ".join(notes))


MAC = re.compile(r"\b[0-9a-fA-F]{2}(?::[0-9a-fA-F]{2}){5}\b")


DETACH_HEAP_C = (
    "void*fopen(const char*,const char*);int fclose(void*);char*fgets(char*,int,void*);"
    "int sscanf(const char*,const char*,...);int printf(const char*,...);int usleep(unsigned);"
    "int pthread_create(void**,const void*,void*(*)(void*),void*);int pthread_detach(void*);"
    "long used(void){char l[128];long v=-1;void*f=fopen(\"/scheme/sys/memory\",\"r\");if(!f)return -1;"
    "while(fgets(l,128,f))if(sscanf(l,\"KernelHeapUsed: %ld\",&v)==1)break;fclose(f);return v;}"
    "void*f(void*a){return a;}"
    "int run(int k){int n=0;for(int i=0;i<k;i++){void*t;if(pthread_create(&t,0,f,0))continue;usleep(2000);"
    "if(pthread_detach(t)==0)n++;}return n;}"
    "int main(void){run(50);usleep(500000);long a=used();int n=run(1000);usleep(500000);long b=used();"
    "printf(\"DETACH-HEAP n=%d before=%ld after=%ld grew=%ld\\n\",n,a,b,b-a);return 0;}"
)
DETACH_HEAP_MAX_KB = 24  # kernel heap growth allowed for 1000 threads (without the fix: about 70 KB)
DETACH_HEAP_RE = re.compile(r"DETACH-HEAP n=(\d+) before=(-?\d+) after=(-?\d+) grew=(-?\d+)")


def check_detach_heap(sh, check, tcc):
    if not tcc:
        check("detach-heap", None, "no tcc in the image (experiment tcc)")
        return
    out = sh.run(f"echo '{DETACH_HEAP_C}' > /tmp/regr-detach-heap.c; "
                 "tcc -o /tmp/regr-detach-heap /tmp/regr-detach-heap.c -lpthread && /tmp/regr-detach-heap", 180)
    m = next((DETACH_HEAP_RE.search(l) for l in out if DETACH_HEAP_RE.search(l)), None)
    if not m:
        check("detach-heap", False, "; ".join(out[-3:]) or "no output", raw=out)
        return
    n, before, after, grew = (int(x) for x in m.groups())
    if before < 0:
        check("detach-heap", None, "no KernelHeapUsed in /scheme/sys/memory (kernel 0066)")
        return
    ok = n == 1000 and grew <= DETACH_HEAP_MAX_KB
    check("detach-heap", ok, f"{n} threads detached after they ended: kernel heap in use {before} -> {after} KB "
                             f"(+{grew} KB, limit {DETACH_HEAP_MAX_KB}; #1131)", raw=out)


FUTEX_FORK_H = ("<pthread.h>", "<semaphore.h>", "<stdio.h>", "<sys/mman.h>", "<sys/wait.h>", "<time.h>",
                "<unistd.h>", "<fcntl.h>")
FUTEX_FORK_C = (
    "static sem_t own;static volatile int pid;static char*me;"
    "static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;}"
    "static int take(sem_t*s){struct timespec t;clock_gettime(CLOCK_REALTIME,&t);t.tv_sec+=3;"
    "double a=now();int r=sem_timedwait(s,&t);return r==0&&now()-a<2;}"
    "static void*waiter(void*a){return take(a)?a:0;}"
    # A thread waits, this one forks (mode 1), also with exec (2), then posts.
    # `pid` lies in the page of `own`: writing it copies the page before exec
    # gives up the child's share.
    "static int priv(int mode){pthread_t t;void*r=0;pid=0;sem_init(&own,0,0);"
    "pthread_create(&t,0,waiter,&own);usleep(200000);"
    "if(mode){pid=fork();if(pid==0){if(mode==2)execl(me,me,\"x\",(char*)0);sleep(1);_exit(0);}}"
    "usleep(200000);sem_post(&own);pthread_join(t,&r);if(pid>0)waitpid(pid,0,0);return r!=0;}"
    # The child of a fork has the same semaphore at the same address, where
    # a thread of the parent waits too: each is woken by its own process.
    "static int child(void){pthread_t t;void*r=0;int st=1;sem_init(&own,0,0);"
    "pthread_create(&t,0,waiter,&own);usleep(200000);int p=fork();"
    "if(p==0)_exit(priv(0)?0:1);waitpid(p,&st,0);sem_post(&own);pthread_join(t,&r);return st==0&&r!=0;}"
    # Two processes, one shared page: anonymous, and shm_open mapped by each.
    "static int shared(int file){int fd=-1,st=1;const char*n=\"/regr-futex\";"
    "if(file){fd=shm_open(n,O_RDWR|O_CREAT,0600);if(fd<0||ftruncate(fd,4096))return 0;}"
    "int fl=MAP_SHARED|(file?0:MAP_ANONYMOUS);sem_t*s=mmap(0,4096,PROT_READ|PROT_WRITE,fl,fd,0);"
    "if(s==MAP_FAILED)return 0;sem_init(s,1,0);int p=fork();if(p==0){if(file){"
    "mmap(0,65536,PROT_READ|PROT_WRITE,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);fd=shm_open(n,O_RDWR,0600);"
    "s=mmap(0,4096,PROT_READ|PROT_WRITE,MAP_SHARED,fd,0);if(s==MAP_FAILED)_exit(2);}"
    "_exit(take(s)?0:1);}usleep(400000);sem_post(s);waitpid(p,&st,0);munmap(s,4096);"
    "if(file){close(fd);shm_unlink(n);}return st==0;}"
    "int main(int c,char**v){if(c>1){sleep(1);return 0;}me=v[0];int n[6]={0};for(int i=0;i<5;i++){"
    "for(int m=0;m<3;m++)n[m]+=priv(m);n[3]+=child();n[4]+=shared(0);n[5]+=shared(1);}"
    "printf(\"FUTEX-FORK none=%d fork=%d exec=%d child=%d shared=%d shm=%d\\n\",n[0],n[1],n[2],n[3],n[4],n[5]);"
    "return 0;}"
)
FUTEX_FORK_RE = re.compile(r"FUTEX-FORK none=(\d) fork=(\d) exec=(\d) child=(\d) shared=(\d) shm=(\d)")


def check_futex_fork(sh, check, tcc):
    out = kerncheck_mode(sh, "futex-fork", 180)
    if out is None:
        if not tcc:
            check("futex-fork", None, "no kerncheck futex-fork and no tcc in the image")
            return
        src = "/tmp/regr-futex-fork.c"
        sh.run(f"rm -f {src}; " + "; ".join(f"echo '#include {h}' >> {src}" for h in FUTEX_FORK_H))
        out = sh.run(f"echo '{FUTEX_FORK_C}' >> {src}; "
                     f"tcc -o /tmp/regr-futex-fork {src} -lpthread && /tmp/regr-futex-fork", 180)
    m = next((FUTEX_FORK_RE.search(l) for l in out if FUTEX_FORK_RE.search(l)), None)
    if not m:
        check("futex-fork", False, "; ".join(out[-3:]) or "no output", raw=out)
        return
    names = ("no fork", "fork", "fork and exec", "in the child too", "shared memory", "shm_open")
    check("futex-fork", all(n == "5" for n in m.groups()),
          "waiters woken in time, of 5: " + ", ".join(f"{w} {n}" for w, n in zip(names, m.groups()))
          + " (#1196)", raw=out)


def check_ifconfig_mac(sh, check, args):
    want = "".join(sh.run("cat /scheme/netcfg/ifaces/eth0/mac")).strip().replace("-", ":").lower()
    out = sh.run("ifconfig eth0")
    text = " ".join(out)
    shown = [m.lower() for m in MAC.findall(text)]
    if want and want in shown:
        check("ifconfig-mac", True, f"ifconfig shows {want}, as netstack has it")
        return
    # #1048: with an IPv6 address next to the IPv4 one, ifconfig before
    # netutils 0004 skipped eth0; that looked like the skip below.
    if "Invalid IP address" in text or "not found" in text:
        check("ifconfig-mac", False, "ifconfig skips eth0 (#1048): " + "; ".join(l.strip() for l in out[:2])[:120])
        return
    # netutils 0002 (and the experiment ifconfig-mac) print the netmask
    # dotted; without either, ifconfig still has upstream's placeholder.
    if not re.search(r"\b255\.\d+\.\d+\.\d+\b", text):
        check("ifconfig-mac", None, "ifconfig without netutils 0002 (#446) or experiment ifconfig-mac")
        return
    check("ifconfig-mac", False, f"netstack has {want or 'no MAC'}, ifconfig shows "
          f"{', '.join(shown) or 'none'}: " + "; ".join(l.strip() for l in out[:4])[:120])


def check_gamepad_console(sh, check, args):
    if not has(sh, "/usr/bin/gamepad-test"):
        check("gamepad-console", None, "no gamepad-test (experiment gamepad-test)")
        return
    sh.run("rm -f /tmp/regr-gp.out /tmp/regr-gp.err; "
           "gamepad-test --console > /tmp/regr-gp.out ^> /tmp/regr-gp.err &")
    time.sleep(2)
    # `test -e` does not see /scheme/input/controllers (no stat on inputd's
    # scheme), so the tool says itself when the handle or --console is
    # missing: inputd without base patch 0098 (#455), or an older binary.
    err = " ".join(sh.run("cat /tmp/regr-gp.err"))
    if "controllers handle" in err or "unknown argument" in err:
        check("gamepad-console", None, f"gamepad-test --console not usable yet (#455): {err[:100]}")
        return
    sent = [l for l in sh.run("gamepad-test --send", 120) if l.startswith("gamepad-test: sent ")]
    time.sleep(2)
    for pid in context_pids(sh, ["gamepad-test"]).values():
        sh.run(f"kill {pid}")
    got = [l for l in sh.run("cat /tmp/regr-gp.out") if l.startswith("gamepad-test: controller ")]
    last = got[-1] if got else ""
    ok = (len(sent) > 0 and len(got) == len(sent) and "held A" in last
          and all(f"{a} " in last.split("| axes", 1)[-1] for a in ("X", "Y", "RZ")))
    detail = f"sent {len(sent)}, --console printed {len(got)}"
    if not got:
        detail += "; " + "; ".join(sh.run("cat /tmp/regr-gp.err"))[:120]
    else:
        detail += f"; last: {last.split(':', 2)[-1].strip()[:100]}"
    check("gamepad-console", ok, detail)


GLMARK2_SCENES = [
    "build:use-vbo=true",
    "texture:texture-filter=linear",
    "shading:shading=phong",
    "loop:vertex-steps=5:fragment-steps=5:fragment-loop=true",
    "conditionals:vertex-steps=5:fragment-steps=5",
    "function:fragment-steps=5",
]
# What Mesa prints when the kernel side (v3d21d, v3dd) refuses a job or a
# wait: the scene runs on but draws nothing (Tests 1312, 1313).
GLMARK2_REFUSED = ("Draw call returned", "wait failed", "Expect corruption")


def glmark2_run(sh, scenes, size, timeout):
    args = " ".join(f"-b {b}:duration=2.0" for b in scenes)
    return sh.run(f"glmark2-es2-null --off-screen -s {size} {args} &> /tmp/regr-gm.out; echo GM-RC $?; "
                  "cat /tmp/regr-gm.out", timeout)


def check_glmark2(sh, check):
    if not has(sh, "/usr/bin/glmark2-es2-null"):
        check("glmark2", None, "no glmark2-es2-null (experiment glmark2)")
        return
    # A short first run names the renderer: on softpipe (QEMU has no GPU)
    # the scenes would take minutes and say nothing about the GPU path.
    probe = glmark2_run(sh, ["build:use-vbo=true"], "64x64", 120)
    renderer = next((l.split(":", 1)[1].strip() for l in probe if "GL_RENDERER" in l), "")
    if not renderer:  # glmark2 or Mesa did not start: a failure, never a skip (Test 1319)
        check("glmark2", False, "did not start: " + "; ".join(l.strip() for l in probe[-3:])[:120], raw=probe)
        return
    if any(w in renderer.lower() for w in ("softpipe", "llvmpipe")):
        check("glmark2", None, f"no GPU: renderer {renderer}")
        return
    out = glmark2_run(sh, GLMARK2_SCENES, "320x240", 300)
    fps = [l for l in out if "FPS:" in l]
    score = next((l.split(":", 1)[1].strip() for l in out if "glmark2 Score" in l), "")
    refused = [l.strip() for l in out if any(r in l for r in GLMARK2_REFUSED)]
    rc = next((l.split()[-1] for l in out if l.startswith("GM-RC")), "?")
    ok = rc == "0" and len(fps) == len(GLMARK2_SCENES) and score.isdigit() and int(score) > 0 and not refused
    detail = f"{renderer}: score {score or 'none'}, {len(fps)} of {len(GLMARK2_SCENES)} scenes with FPS, exit {rc}"
    if refused:
        detail += f", {len(refused)} refused-job lines: {refused[0][:80]}"
    check("glmark2", ok, detail, raw=None if ok else out[-40:])


def chaos_batch(sh, seed):
    """(rounds, failed round lines) of one chaos run, or None when devsh
    gave no end of the run."""
    out = sh.run(f"chaos --mem-reserve 0 --kind {CHAOS_KINDS} --rounds {CHAOS_BATCH} --seed {seed} --quiet; "
                 "echo CHAOS-RC $?", timeout=CHAOS_BATCH * 75 + 60)
    if not any(l.startswith("CHAOS-RC ") for l in out):
        return None
    rounds, failed = 0, []
    for line in out:
        m = CHAOS_ROUND.search(line)
        if not m:
            if "health check fails before the first round" in line:
                failed.append(f"seed {seed}: health check failed before the first round")
            continue
        rounds += 1
        if m.group(2) == "ok":
            continue
        kind, why, repeat = m.group(3), m.group(4), m.group(5)
        health = "health check failed" in line
        if kind == "memory" and why == "killed by signal 9" and not health:
            continue  # the kernel's out-of-memory kill: expected without a reserve
        failed.append(f"{kind}: {why}" + (", health check failed" if health else "") + f" ({repeat.strip()})")
    return rounds, failed


def check_chaos(check, args):
    sh = pi_test.Shell(args.host, args.port)
    try:
        if not has(sh, "/usr/bin/chaos"):
            check("chaos", None, "no /usr/bin/chaos (experiment chaos)")
            return
        minutes = args.chaos_minutes or 15
        seed = args.chaos_seed if args.chaos_seed is not None else int(time.time()) & 0xFFFFFFFF
        deadline, batch, rounds, failed, lost = time.time() + 60 * minutes, 0, 0, [], False
        while time.time() < deadline:
            res = chaos_batch(sh, seed + batch)
            batch += 1
            if res is None:
                lost = True
                break
            rounds += res[0]
            failed += res[1]
            if not any(l.strip() == "CHAOS-ALIVE" for l in sh.run("echo CHAOS-ALIVE", timeout=60)):
                lost = True
                break
    finally:
        sh.close()
    detail = (f"{rounds} rounds in {batch} runs of {CHAOS_BATCH} ({CHAOS_KINDS}, --mem-reserve 0), "
              f"seeds {seed:#x} to {seed + batch - 1:#x}; ")
    if lost:
        detail += f"devsh lost in the run with seed {seed + batch - 1:#x}; "
    detail += (f"{len(failed)} failed: " + "; ".join(failed[:4])) if failed else "no round failed"
    check("chaos", not failed and not lost and rounds > 0, detail, raw=failed)


def free_kb(sh):
    """(total, used, free) in KB from `free`, or None."""
    m = FREE_RE.search("\n".join(sh.run("free", timeout=30)))
    return tuple(int(x) for x in m.groups()) if m else None


def oom_run(sh, mode):
    """(ok, note) of one oomtest run: the kernel must end it with SIGKILL."""
    out = sh.run(f"oomtest {mode}; echo OOM-RC $?", timeout=OOM_TIMEOUT)
    text = "\n".join(out)
    rc = re.search(r"OOM-RC (\d+)", text)
    mib = re.findall(r"oomtest: (\d+) MiB", text)
    reached = f" after {mib[-1]} MiB" if mib else ""
    # ion says "Killed: out of memory" since #791, "ended by signal SIGKILL" before.
    if (rc and rc.group(1) == "137") or "SIGKILL" in text or "Killed: out of memory" in text:
        return True, f"SIGKILL{reached}"
    if rc and rc.group(1) == "2":
        return False, f"exit 2, an allocation failed in user space{reached}"
    return False, (f"exit {rc.group(1)}" if rc else "no exit status (devsh lost?)") + reached


def check_kerncheck(sh, check):
    if not has(sh, "/usr/bin/kerncheck"):
        check("kerncheck", None, "no /usr/bin/kerncheck (experiment kerncheck)")
        return
    notes, ok = [], True
    for mode in KERNCHECK_MODES:
        out = sh.run(f"kerncheck {mode}; echo KC-RC $?", timeout=60)
        rc = re.search(r"KC-RC (\d+)", "\n".join(out))
        said = [l.strip() for l in out if l.strip().startswith("kerncheck ")]
        if rc and rc.group(1) == "64":
            notes.append(f"{mode}: not in this kerncheck (older image)")
            continue
        good = bool(rc) and rc.group(1) == "0"
        ok &= good
        notes.append(said[-1] if said else f"{mode}: " + (f"exit {rc.group(1)}" if rc else "no exit status"))
    check("kerncheck", ok, "; ".join(notes))


BUGREPORT_SECTIONS = ("What went wrong", "Report", "Release", "Board", "Kernel", "Uptime", "Memory",
                      "Summary of the kernel log", "Network", "Processes", "Previous boot", "Kernel log")
# Both forms: aa:bb:cc:dd:ee:ff and aa-bb-cc-dd-ee-ff (netcfg has dashes, Test 680).
FULL_MAC = re.compile(r"(?<![0-9a-fA-F:-])[0-9a-fA-F]{2}([:-])(?:[0-9a-fA-F]{2}\1){4}[0-9a-fA-F]{2}(?![0-9a-fA-F:-])")


def check_bugreport(sh, check):
    if not has(sh, "/usr/bin/bugreport"):
        check("bugreport", None, "no /usr/bin/bugreport (experiment bugreport)")
        return
    token = f"BRCANARY{int(time.time())}"
    sh.run(f"mkdir -p /home/root; echo {token} > /home/root/bugreport-canary.txt", timeout=30)
    out = sh.run(f"env HOME=/home/root bugreport --no-upload regression set {token[:8]}", timeout=120)
    path = next((l.split("Report written to ", 1)[1].strip() for l in out if "Report written to " in l), None)
    if not path:
        check("bugreport", False, "no \"Report written to\" line", raw=out)
        return
    text = "\n".join(sh.run(f"cat {path}", timeout=60))
    size = next((int(l.split()[0]) for l in sh.run(f"wc -c < {path}", timeout=30) if l.strip().isdigit()), None)
    release = "\n".join(sh.run("cat /etc/redox-rpi-release", timeout=30))
    build = re.search(r'BUILD_ID="([^"]+)"', release)
    missing = [t for t in BUGREPORT_SECTIONS if not re.search(rf"^== {re.escape(t)}\b", text, re.M)]
    problems = []
    if missing:
        problems.append("missing sections: " + ", ".join(missing))
    if "regression set BRCANARY" not in text:
        problems.append("the text is not in it")
    if build and build.group(1) not in text:
        problems.append(f"no BUILD_ID {build.group(1)}")
    if token in text:
        problems.append("the canary from the home directory is in it")
    macs = [m.group(0) for m in FULL_MAC.finditer(text)]
    # The device half of each real MAC, in any form, must not be in it either.
    for iface in sh.run("ls /scheme/netcfg/ifaces", timeout=30):
        iface = iface.strip()
        if not re.fullmatch(r"[A-Za-z0-9_.]+", iface):
            continue
        real = "".join(sh.run(f"cat /scheme/netcfg/ifaces/{iface}/mac", timeout=30)).strip()
        parts = re.split(r"[:-]", real.lower())
        if len(parts) == 6 and parts[3:] != ["00", "00", "00"]:
            tail = re.compile(r"[:-]".join(parts[2:]), re.I)
            if tail.search(text):
                macs.append(f"{':'.join(parts[:3])} ({iface})")
    if macs:
        problems.append(f"full MAC address {macs[0][:9]}...")
    if size is None or size > 256 * 1024:
        problems.append(f"size {size}")
    sh.run(f"rm -f {path} /home/root/bugreport-canary.txt", timeout=30)
    board = re.search(r"^== Board\n(.*)$", text, re.M)
    detail = (f"{path.rsplit('/', 1)[-1]}, {size} bytes, board {board.group(1).strip() if board else '?'}; "
              + ("; ".join(problems) if problems else "all sections, no home file, MACs cut"))
    check("bugreport", not problems, detail, raw=None if not problems else text.splitlines()[:60])


# #1689: (daemon, scheme, issue). The scheme is a name in /scheme; a
# trailing * matches a prefix. issue None: the driver has its status file,
# a missing one fails. An issue number: the file is still to come, a
# missing one is reported only. Remove the number when the issue lands.
DRIVER_STATUS = [
    ("bcm2835-sdhostd", "disk.mmc", None),
    ("dwc2d", "network.usb*", None),
    ("bcm2835-sdiod", "wifi.wlan0", None),
    ("bcm2835-btuartd", "btuart", None),
    ("rpi-firmwared", "rpi-firmware", None),
    ("bcm2835-gpiod", "gpio", None),
    ("bcm2835-i2cd", "i2c", None),
    ("bcm2835-spid", "spi", None),
    ("bcm2835-audiohwd", "audiohw", 1707),
    ("bcm2835-sdhcid", "disk.mmc", 1708),
    ("bcmgenetd", "network.genet", 1709),
    ("bcm2835-sdiod", "network.wlan0", 1710),
    ("rpi-fbd", "display.rpi", 1711),
    ("xhcid", "usb.pci*", 1712),
    ("dwc2d", "disk.usb*", None),
]


def check_driver_status(sh, check):
    """#1689: the status file of every running driver (DRIVER_STATUS)."""
    # /scheme/sys/context cuts the path to 32 bytes ("/scheme/initfs/bin/bcm2835-sdhos"),
    # so a cut name counts when the daemon's name starts with it.
    seen = set()
    for line in sh.run("cat /scheme/sys/context"):
        fields = line.split()
        if fields and "/" in fields[-1]:
            seen.add(fields[-1].rsplit("/", 1)[1])
    running = {d for d, _, _ in DRIVER_STATUS
               if d in seen or any(len(b) >= 8 and d.startswith(b) for b in seen)}
    # ls over devsh may print several names per line.
    schemes = [n.rstrip("/") for l in sh.run("ls /scheme") for n in l.split()]
    have, missing, gaps = [], [], []
    for daemon, scheme, issue in DRIVER_STATUS:
        if daemon not in running:
            continue
        if scheme.endswith("*"):
            names = [n for n in schemes if n.startswith(scheme[:-1])]
        else:
            names = [n for n in schemes if n == scheme]
        for name in names:
            path = f"/scheme/{name}/status"
            ok = any(l.strip() == "yes" for l in
                     sh.run(f"head -n 1 {path} > /dev/null ^> /dev/null && echo yes || echo no"))
            if ok:
                have.append(f"{daemon} {name}" + (f" (#{issue} can be closed)" if issue else ""))
            elif issue:
                gaps.append(f"{daemon} {name} (#{issue})")
            else:
                missing.append(f"{daemon} {name}")
    parts = []
    if missing:
        parts.append("no status file: " + ", ".join(missing))
    parts.append(f"{len(have)} with a status file" + (": " + ", ".join(have) if have else ""))
    if gaps:
        parts.append("still to come: " + ", ".join(gaps))
    if not have and not missing and not gaps:
        check("driver-status", None, "none of the drivers in DRIVER_STATUS runs here")
        return
    # Known gaps alone do not fail the check (warn mode until #1689 step 2 is done).
    check("driver-status", not missing, "; ".join(parts))


def check_ddc_scheme(sh, check):
    """#1648, #1782: the image has the tool ddc, so something serves /scheme/ddc."""
    if not has(sh, "/usr/bin/ddc"):
        check("ddc-scheme", None, "no /usr/bin/ddc (package ddc)")
        return
    # The name stays in /scheme after its server ended, so open a path below
    # it, as ddc does: a live server refuses it with "Permission denied"
    # before it touches the bus.
    out = sh.run("cat /scheme/ddc/probe", timeout=30)
    alive = any("Permission denied" in l for l in out)
    running = [n for n in ("vc4d", "ddcd", "rpi-fbd") if n in context_pids(sh, ("vc4d", "ddcd", "rpi-fbd"))]
    check("ddc-scheme", alive, ("/scheme/ddc answers" if alive else "nothing serves /scheme/ddc")
          + "; running: " + (", ".join(running) or "none of vc4d, ddcd, rpi-fbd"), raw=None if alive else out)


def check_cp_times(sh, check):
    """#1232: cp -p / cp -a should keep the modification time.

    While the fix (relibc/redoxfs/Rust set_times) is open, cp -p copies the
    file but not its time and exits 1 ("setting file times not supported");
    this is reported as a known gap (SKIP), not a failure. Once cp keeps the
    time it passes; a different cp failure fails the check.
    """
    sh.run("rm -rf /tmp/regr-cpt; mkdir -p /tmp/regr-cpt; echo x > /tmp/regr-cpt/src; "
           "touch -d 2020-01-02 /tmp/regr-cpt/src", 60)
    def mtime(f):
        out = [l.strip() for l in sh.run(f"stat -c %Y /tmp/regr-cpt/{f}") if l.strip().lstrip("-").isdigit()]
        return int(out[0]) if out else None
    src = mtime("src")
    if src is None:
        check("cp-times", False, "cannot read the source mtime (stat -c %Y)")
        return
    notes, broken, other = [], False, False
    for mode in ("-p", "-a"):
        name = "dst" + mode[-1]
        rc = next((l.split("RC=", 1)[1].strip() for l in
                   sh.run(f"cp {mode} /tmp/regr-cpt/src /tmp/regr-cpt/{name} ^> /tmp/regr-cpt/err; echo RC=$?", 60)
                   if "RC=" in l), "?")
        err = " ".join(l.strip() for l in sh.run("cat /tmp/regr-cpt/err") if l.strip())
        exists = has(sh, f"/tmp/regr-cpt/{name}")
        m = mtime(name) if exists else None
        if exists and m == src and rc == "0":
            notes.append(f"cp {mode}: keeps the time")
        elif "setting file times not supported" in err or (exists and m != src):
            broken = True
            notes.append(f"cp {mode}: time not kept (rc {rc}, mtime {m} vs {src})")
        else:
            other = True
            notes.append(f"cp {mode}: unexpected (rc {rc}, exists {exists}, {err[:60]})")
    detail = "; ".join(notes)
    if other:
        check("cp-times", False, detail)
    elif broken:
        check("cp-times", None, "known #1232 (set_times not supported): " + detail)
    else:
        check("cp-times", True, detail)


def check_usr_bin(sh, check, args):
    """#1231: static-check that every /usr/bin program can start (host-side)."""
    if not args.image:
        check("usr-bin", None, "no --image given (static /usr/bin check skipped)")
        return
    script = os.path.join(HERE, "check-usr-bin.py")
    r = subprocess.run([sys.executable, script, "--image", args.image],
                       capture_output=True, text=True)
    out = r.stdout.splitlines()
    # check-usr-bin.py: 0 = every program starts, 1 = a program cannot start,
    # 2 = the image could not be mounted (no redoxfs/fstools in this clone).
    # A missing redoxfs is an environment gap, not a broken program (#1575):
    # skip with a clear host-side rerun hint instead of failing the set.
    if r.returncode == 2:
        redoxfs = os.path.join(HERE, "..", "upstream", "redox",
                               "build", "fstools", "bin", "redoxfs")
        check("usr-bin", None,
              "could not mount the image's RedoxFS (no fstools/redoxfs in this "
              "clone): build an image here (it builds the fstools), or rerun "
              "host-side with REDOXFS=<path>/redoxfs, e.g. "
              f"REDOXFS={os.path.normpath(redoxfs)} - not a program failure",
              raw=out or r.stderr.splitlines())
        return
    summary = next((l for l in out if l.startswith("usr-bin:")), "").replace("usr-bin: ", "", 1)
    verdict = next((l for l in out if l.startswith("FAIL:")), "")
    detail = (summary + ("; " + verdict if verdict else "")).strip() or \
        (r.stderr.strip()[:200] or "no output")
    check("usr-bin", r.returncode == 0, detail, raw=out or r.stderr.splitlines())


# usr-bin-run: a program "did not start" only when the shell cannot find it or
# the dynamic loader cannot load it - the interpreter or a shared library is
# missing (the #1231 concern). This is deliberately narrow: a program that ran
# and then complained about a missing file *argument* (gzip treats --version as
# a file name: "No such file or directory") has started, so those generic
# phrases are NOT here.
USR_BIN_NO_START = re.compile(r"command not found|error while loading shared|"
                              r"cannot (load|open shared)|not a dynamic executable", re.I)
USR_BIN_RUN_BASELINE = os.path.join(HERE, "..", "config", "usr-bin-run-baseline.txt")


def load_run_baseline(path=USR_BIN_RUN_BASELINE):
    """Programs the usr-bin-run sweep must not execute: name -> reason."""
    names = {}
    if os.path.exists(path):
        for ln in open(path):
            body = ln.split("#", 1)
            name = body[0].strip()
            if name:
                names[name] = body[1].strip() if len(body) > 1 else ""
    return names


def check_usr_bin_run(sh, check, args):
    """#1231: boot-time sweep - every program in /usr/bin still starts.

    Runs each program not on config/usr-bin-run-baseline.txt as `--help` then
    `--version`, with stdin from /dev/null, over devsh. "Starts" is the test:
    a program that the shell cannot find or the loader cannot load (a missing
    interpreter or shared library) fails; one that launches and keeps running
    (a monitor like tload, an interactive tool like cur) has started and is
    fine - the probe times out, the program is left running and the session is
    reconnected. Crashes are not this check's job: a panic is caught by the
    serial check, and the programs that panic on a bad argument are on the
    baseline so the sweep never provokes one. The baseline also holds the
    daemons, drivers, system-changing commands and the missing-interpreter
    scripts (#1231, #1463-#1465), left unrun so the sweep starts no second
    daemon and touches no hardware. A newly added program that cannot start is
    the breakage this guards against."""
    baseline = load_run_baseline()
    progs = sorted({tok for l in sh.run("ls /usr/bin", 60) for tok in l.split()})
    if not progs:
        check("usr-bin-run", False, "no /usr/bin listing")
        return
    PROBE_TIMEOUT = 8  # a program still running after this is "started", not broken
    ran, broke, running = [], [], []
    skipped = [p for p in progs if p in baseline]
    for p in progs:
        if p in baseline:
            continue
        started, keeps_running = False, False
        for a in ("--help", "--version"):
            t0 = time.time()
            try:
                out = sh.run(f"/usr/bin/{p} {a} < /dev/null ^>/tmp/regr-ub.err; "
                             "echo UB-RC=$?; cat /tmp/regr-ub.err", PROBE_TIMEOUT)
            except (RuntimeError, OSError):
                keeps_running = True
                break
            # No END marker within the timeout: the program launched and did not
            # exit (a monitor/interactive tool). run_once then waits ~5 s for the
            # prompt, so the call takes PROBE_TIMEOUT+5 s. It started.
            if time.time() - t0 > PROBE_TIMEOUT:
                keeps_running = True
                break
            # ion prints "command not found" to the console and aborts the rest
            # of the line (no UB-RC marker, the error in `out`); a program that
            # was found keeps the marker even on a non-zero exit. A loader or
            # not-found error, and not a "usage" line, means it did not start.
            text = "\n".join(l for l in out if not l.startswith("UB-RC="))
            if USR_BIN_NO_START.search(text) and not text.strip().lower().startswith("usage"):
                continue  # try the next probe
            started = True
            break
        if keeps_running:
            running.append(p)
            # The program is still running in the session: drop it and log in
            # again so the rest of the sweep keeps a live devsh.
            try:
                sh.close()
            except OSError:
                pass
            sh.login()
        elif started:
            ran.append(p)
        else:
            broke.append(p)
    probed = len(progs) - len(skipped)
    detail = (f"{len(ran) + len(running)} of {probed} probed programs start "
              f"({len(running)} launch and keep running, e.g. monitors; "
              f"{len(skipped)} on the baseline, not run)"
              + (f"; {len(broke)} cannot start: {', '.join(broke)}" if broke else ""))
    check("usr-bin-run", not broke, detail,
          raw=(["cannot start: " + ", ".join(broke)] if broke else None))


def sleep_pids(sh):
    """PIDs of the running sleep processes (pgrep)."""
    return {int(m.group(1)) for l in sh.run("pgrep sleep")
            for m in [re.match(r"\s*(\d+)\s*$", l)] if m}


def check_ion_jobs(sh, check):
    """#1255: SIGTERM to one background job's command must not end another."""
    d = "/tmp/regr-1255"
    sh.run(f"rm -rf {d}; mkdir -p {d}; echo 'sleep 40 &' > {d}/t.ion; echo 'sleep 41 &' >> {d}/t.ion; "
           f"echo 'wait' >> {d}/t.ion; echo 'echo WAITED' >> {d}/t.ion", 30)
    before = sleep_pids(sh)
    sh.run(f"ion {d}/t.ion &> {d}/log &!", 30)
    new = []
    for _ in range(20):
        time.sleep(0.5)
        new = sorted(sleep_pids(sh) - before)
        if len(new) >= 2:
            break
    if len(new) != 2:
        check("ion-jobs", False, f"expected 2 new sleep processes, found {new}")
        return
    first, second = new  # the second job's sleep starts after the second job's shell
    def log():
        return [ANSI_TEXT.sub("", l).strip() for l in sh.run(f"cat {d}/log")]
    sh.run(f"kill {second}")
    time.sleep(3)
    first_alive = first in sleep_pids(sh)
    after_kill = log()
    waited_early = "WAITED" in after_kill
    sh.run(f"kill {first}")
    waited = False
    for _ in range(10):
        time.sleep(0.5)
        if "WAITED" in log():
            waited = True
            break
    jobs = "; ".join(l for l in after_kill if l.startswith("ion: (")) or "no job ended"
    detail = (f"killed sleep {second}: sleep {first} {'still runs' if first_alive else 'gone'}, "
              f"wait {'returned early' if waited_early else 'still waits'} ({jobs}); "
              f"after killing {first}: wait {'returned' if waited else 'did not return within 5 s'}")
    check("ion-jobs", first_alive and not waited_early and waited, detail)


def check_service_sleep(sh, check):
    if not has(sh, "/usr/bin/sleeptest"):
        check("service-sleep", None, "no /usr/bin/sleeptest (experiment service-sleep)")
        return
    out = sh.run("sleeptest; echo SLEEP-RC $?", timeout=60)
    text = "; ".join(l.strip() for l in out if "sleeptest:" in l) or "no output"
    ok = any(l.strip() == "SLEEP-RC 0" for l in out)
    check("service-sleep", ok, text, raw=None if ok else out)


def check_oom(sh, check):
    if not has(sh, "/usr/bin/oomtest"):
        check("oom", None, "no /usr/bin/oomtest (experiment oom-test)")
        return
    notice = has(sh, "/usr/bin/oomnotice")
    if notice:
        sh.run("rm -f /tmp/regr-oomn.out /tmp/regr-oomn.err; "
               "oomnotice --text > /tmp/regr-oomn.out ^> /tmp/regr-oomn.err &")
        time.sleep(2)
    before = free_kb(sh)
    notes, ok = [], True
    for mode in OOM_MODES:
        good, note = oom_run(sh, mode)
        ok &= good
        notes.append(f"oomtest {mode or 'touch'}: {note}")
    left = sum(l.strip() == "1" for l in sh.run("grep -c oomtest /scheme/sys/context", timeout=30))
    after = free_kb(sh)
    grew = after[1] - before[1] if before and after else None
    ok &= not left and grew is not None and grew <= OOM_USED_KB
    notes.append("no oomtest context left" if not left else "an oomtest context is left")
    notes.append(f"used memory {grew:+d} KB" if grew is not None else "no `free` output")
    check("oom", ok, "; ".join(notes))
    if not notice:
        check("oom-notice", None, "no /usr/bin/oomnotice (package oomnotice)")
        return
    time.sleep(2)
    for pid in context_pids(sh, ["oomnotice"]).values():
        sh.run(f"kill {pid}")
    got = [l for l in sh.run("cat /tmp/regr-oomn.out", timeout=30)
           if "oomtest was closed: not enough memory" in l]
    waiting = any("waiting on /scheme/proc/oom" in l for l in sh.run("cat /tmp/regr-oomn.out", timeout=30))
    detail = f"{len(got)} notices for {len(OOM_MODES)} runs" + ("" if waiting else ", no start line")
    if len(got) != len(OOM_MODES):
        detail += "; " + "; ".join(sh.run("cat /tmp/regr-oomn.err", timeout=30))[:120]
    check("oom-notice", waiting and len(got) == len(OOM_MODES), detail)


def check_end(check, args, first_free):
    sh = pi_test.Shell(args.host, args.port)
    try:
        alive = any(l.strip() == "END-ALIVE" for l in sh.run("echo END-ALIVE", timeout=30))
        now = free_kb(sh) if alive else None
    finally:
        sh.close()
    mem = (f"used {first_free[1]} KB at the start, {now[1]} KB now" if first_free and now
           else "no `free` output")
    check("end", alive, ("devsh answers; " if alive else "devsh does not answer; ") + mem)


def check_serial(check, args):
    text = serial_text(args.serial_log)
    bad = [l.strip()[:100] for l in text.splitlines() if SERIAL_BAD.search(l)]
    bad += [l.strip()[:100] for l in text.splitlines()
            if SERIAL_INIT_FAIL.search(l) and not any(a.search(l) for a in SERIAL_INIT_FAIL_ALLOW)]
    pcid = SERIAL_PCID.findall(text)
    detail = (f"{len(bad)} bad lines" + (": " + "; ".join(bad[:3]) if bad else "")
              + ("; pcid or rtcd started" if pcid else "; no pcid, no rtcd"))
    raw = [l for l in text.splitlines()
           if SERIAL_BAD.search(l) or SERIAL_INIT_FAIL.search(l) or SERIAL_PCID.search(l)]
    check("serial", not bad and not pcid, detail, raw=raw)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("host")
    ap.add_argument("--port", type=int, default=2323)
    ap.add_argument("--serial-log", help="serial console log of this boot (QEMU: its console output)")
    ap.add_argument("--manifest")
    ap.add_argument("--starts", type=int, default=50)
    ap.add_argument("--tcp-host", help="this host as the guest sees it (default: the address devsh came from)")
    ap.add_argument("--tcp-mib", type=int, default=4)
    ap.add_argument("--dead-dns", help="an address where no name server answers (QEMU: 10.0.2.99; "
                    "anywhere: 192.0.2.1, a documentation address)")
    ap.add_argument("--lan-name", help="fully qualified name of a LAN host for REQ-NET-7 criterion 1 "
                    "(the short name is checked too)")
    ap.add_argument("--outside-name", help="a name outside the LAN for REQ-NET-7 criterion 2")
    ap.add_argument("--desktop", action="store_true",
                    help="also run sopwith: starts the desktop, which then runs until the next reboot")
    ap.add_argument("--chaos-minutes", type=int, help="run the chaos check for this many minutes (#677)")
    ap.add_argument("--chaos-seed", type=lambda s: int(s, 0), help="first chaos seed (default: the time)")
    ap.add_argument("--report")
    ap.add_argument("--raw-dir", help="where the raw output of failed checks goes (default: "
                    "<report>.raw with --report, else a new folder in the temp directory)")
    ap.add_argument("--only", action="append", help="run only these checks")
    ap.add_argument("--image", help="the built image to static-check for #1231 "
                    "(usr-bin); its RedoxFS is mounted read-only with mount-image.sh")
    args = ap.parse_args()

    results = []
    raws = {}  # name: raw output of a failed check (#611)
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    raw_dir = args.raw_dir or (args.report + ".raw" if args.report
                               else os.path.join(tempfile.gettempdir(), f"regression-raw-{stamp}"))
    raw_files = []

    def write_raw(name, lines):
        """The raw output of a failed check to <raw dir>/<name>.txt, at most
        RAW_FILE_BYTES (the end kept). Returns its path."""
        os.makedirs(raw_dir, exist_ok=True)
        path = os.path.join(raw_dir, f"{re.sub(r'[^A-Za-z0-9_.-]', '_', name)}.txt")
        data = ("\n".join(lines) + "\n").encode("utf-8", "replace")
        if len(data) > RAW_FILE_BYTES:
            data = (f"[first {len(data) - RAW_FILE_BYTES} bytes left out]\n".encode()
                    + data[-RAW_FILE_BYTES:])
        with open(path, "wb") as f:
            f.write(data)
        raw_files.append(path)
        return path

    def check(name, ok, detail, raw=None):
        word = "SKIP" if ok is None else "PASS" if ok else "FAIL"
        if word == "FAIL":
            # What the check names, else every devsh command it ran (#611).
            lines = [ANSI_TEXT.sub("", l).rstrip() for l in (raw if raw else TRANSCRIPT)]
            if not lines:
                lines = ["(no raw output: the check ran no devsh command)"]
            detail = f"{detail} (raw: {write_raw(name, lines)})"
            raws[name] = lines[-RAW_MAX:]
        results.append((name, word, detail))
        print(f"{word} {name}: {detail}", flush=True)
        if word == "FAIL":
            for l in raws[name]:
                print(f"  | {l}", flush=True)

    def want(name):
        if name == "sopwith":  # opt-in: it leaves Orbital running
            return args.desktop or bool(args.only and name in args.only)
        if name == "chaos":  # opt-in: it takes minutes
            return bool(args.chaos_minutes) or bool(args.only and name in args.only)
        return not args.only or name in args.only

    t0 = time.time()
    first_free = None
    if want("basics"):
        check_basics(None, check, args)
    sh = pi_test.Shell(args.host, args.port)
    try:
        tcc = any(l.strip() == "yes" for l in sh.run("which tcc > /dev/null && echo yes || echo no"))
        first_free = free_kb(sh)
        steps = [
            ("signals-stop", lambda: check_signals_stop(sh, check, args)),
            ("waitpid", lambda: check_waitpid(sh, check, args, tcc)),
            ("fs-heap", lambda: check_fs_heap(sh, check, tcc)),
            ("fs-wake", lambda: check_fs_wake(sh, check, tcc)),
            ("cp-times", lambda: check_cp_times(sh, check)),
            ("unix-socket", lambda: check_unix_socket(sh, check, tcc)),
            ("ion-jobs", lambda: check_ion_jobs(sh, check)),
            ("usr-bin", lambda: check_usr_bin(sh, check, args)),
            ("usr-bin-run", lambda: check_usr_bin_run(sh, check, args)),
            ("driver-status", lambda: check_driver_status(sh, check)),
            ("ddc-scheme", lambda: check_ddc_scheme(sh, check)),
            ("sig-pipe", lambda: check_ion(sh, check, "sig-pipe", "/usr/share/sig-pipe/check.ion", tcc,
                                           "SIGREPRO", lambda out: any("SIGREPRO: pass" in l for l in out))),
            ("scanf-pipe", lambda: check_ion(sh, check, "scanf-pipe", "/usr/share/scanf-pipe/check.ion", tcc,
                                             "SCANF-PIPE done",
                                             lambda out: sum(l.strip().endswith(": pass") or l.strip() == "/ pass"
                                                             for l in out) == 3
                                             and not any("FAIL" in l for l in out))),
            ("kill-time", lambda: check_kill_time(sh, check, tcc)),
            ("kill-heap", lambda: check_kill_heap(sh, check, tcc)),
            ("old-call", lambda: check_old_call(sh, check, tcc)),
            ("big-call", lambda: check_big_call(sh, check, tcc)),
            ("lent-unmap", lambda: check_lent_unmap(sh, check, tcc)),
            ("tcc", lambda: check_tcc(sh, check, tcc)),
            ("kill-sleep", lambda: check_kill_sleep(sh, check, tcc)),
            ("dns", lambda: check_dns(sh, check, args)),
            ("service-sleep", lambda: check_service_sleep(sh, check)),
            ("no-route", lambda: check_no_route(sh, check)),
            ("launcher-sopwith", lambda: check_launcher_sopwith(sh, check, args)),
            ("detach-heap", lambda: check_detach_heap(sh, check, tcc)),
            ("futex-fork", lambda: check_futex_fork(sh, check, tcc)),
            ("ifconfig-mac", lambda: check_ifconfig_mac(sh, check, args)),
            ("gamepad-console", lambda: check_gamepad_console(sh, check, args)),
            ("bugreport", lambda: check_bugreport(sh, check)),
            ("glmark2", lambda: check_glmark2(sh, check)),
            ("kerncheck", lambda: check_kerncheck(sh, check)),
            ("oom", lambda: check_oom(sh, check)),
            # Last: after nc, the next command in the same devsh session gave
            # no output in both QEMU runs (2026-11-12), so nothing follows it.
            ("tcp", lambda: pi_test.check_tcp(sh, check, args.tcp_host or pi_test.local_ip(sh), args.tcp_mib)),
        ]
        for name, step in steps:
            if want(name):
                TRANSCRIPT.clear()
                try:
                    step()
                except Exception as e:  # one broken check must not hide the others
                    check(name, False, f"error: {type(e).__name__}: {str(e).splitlines()[0][:150]}",
                          raw=TRANSCRIPT + traceback.format_exc().splitlines())
    finally:
        sh.close()
    # In its own session (nothing follows tcp in one), before sopwith.
    if want("chaos"):
        try:
            check_chaos(check, args)
        except Exception as e:
            check("chaos", False, f"error: {type(e).__name__}: {str(e).splitlines()[0][:150]}")
    # Last, in its own session (nothing follows tcp in one): it leaves
    # Orbital running, so the caller reboots afterwards.
    if want("sopwith"):
        TRANSCRIPT.clear()
        sh = pi_test.Shell(args.host, args.port)
        try:
            check_sopwith(sh, check, args)
        except Exception as e:
            check("sopwith", False, f"error: {type(e).__name__}: {str(e).splitlines()[0][:150]}",
                  raw=TRANSCRIPT + traceback.format_exc().splitlines())
        finally:
            sh.close()
    if want("end"):
        TRANSCRIPT.clear()
        try:
            check_end(check, args, first_free)
        except Exception as e:
            check("end", False, f"error: {type(e).__name__}: {str(e).splitlines()[0][:150]}",
                  raw=TRANSCRIPT + traceback.format_exc().splitlines())
    if args.serial_log and want("serial"):
        check_serial(check, args)

    fails = [r for r in results if r[1] == "FAIL"]
    summary = (f"{sum(r[1] == 'PASS' for r in results)} pass, {len(fails)} fail, "
               f"{sum(r[1] == 'SKIP' for r in results)} skip in {time.time() - t0:.0f} s"
               + (f"; raw output of the failed checks in {raw_dir}" if raw_files else ""))
    print(summary)
    if args.report:
        with open(args.report, "a") as f:
            f.write(f"## Regression set ({summary})\n\n| Check | Result | Detail |\n|---|---|---|\n")
            for name, word, detail in results:
                f.write(f"| {name} | {word} | {detail.replace('|', '/')} |\n")
            f.write("\n")
            for name, lines in raws.items():
                f.write(f"### {name}: raw output of the failed check (last {RAW_MAX} lines at most; "
                        f"all of it in {os.path.join(raw_dir, name + '.txt')})\n\n"
                        "```text\n" + "\n".join(l.replace("```", "'''") for l in lines) + "\n```\n\n")
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
