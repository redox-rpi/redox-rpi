import re
p='queue.md'; s=open(p).read()
m=re.search(r'\*\*Next number: (\d+)\*\*', s); n=int(m.group(1))
s=s.replace(m.group(0), f'**Next number: {n+1}**')
row=(f"| {n} | v0.11.0, [#1732](https://github.com/redox-rpi/redox-rpi/issues/1732), PR [#1738](https://github.com/redox-rpi/redox-rpi/pull/1738) (stacked on #1731), redox-rpi branch `getty-relogin-1732` at `7badb430`: "
"**serial logout gives a new login prompt. Lab Pi 3B+, network boot, automated over the serial console, no person, no card write, one boot, about 15 minutes.** "
"Payload `$WORK/eintr-1728/keep/getty-7badb430/` (`sha256sum -c SHA256SUMS` first; stage its `bootloader-live.efi` with the image). "
"(1) seconds from power-on to `redox login:`; "
"(2) three rounds on the serial console: log in as `root`, type `exit`, note the seconds until the next `redox login:` (give up after 40 s); "
"(3) over devsh: `cat /scheme/sys/context`, only the getty and login lines into the report; "
"(4) `regression-set.py` from the same branch, as usual. "
"**Pass:** (2) a new prompt in every round within 40 s; (3) both gettys run; (4) as main; 0 panics. "
"Results to reports/{n}.md and the Architect session. "
f"| Architect (#1732) | build host `$WORK/eintr-1728/keep/getty-7badb430/`; QEMU: 3 of 3 rounds, a new prompt within 0.5 s; without 0317 round 1 failed | lab Pi 3B+, network boot, serial | ready, automated |\n")
first=re.search(r'^\| \d+ \|', s, re.M)
s=s[:first.start()]+row+s[first.start():]
open(p,'w').write(s); print(n)
