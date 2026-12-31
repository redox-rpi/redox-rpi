import re
p='queue.md'; s=open(p).read()
m=re.search(r'\*\*Next number: (\d+)\*\*', s); n=int(m.group(1))
s=s.replace(m.group(0), f'**Next number: {n+1}**')
row=(f"| {n} | v0.11.0, [#1728](https://github.com/redox-rpi/redox-rpi/issues/1728), PR [#1731](https://github.com/redox-rpi/redox-rpi/pull/1731), redox-rpi branch `eintr-1728` at `b725a950`. "
"**Daemons survive a signal: SIGCONT to ramfs, fbbootlogd, bcm2835-sdhostd, fbcond, getty and ptyd on the real Pi. Lab Pi 3B+, automated, network boot, serial plus devsh, no person, no card write, about 15 minutes.** "
"Payload `$WORK/eintr-1728/keep/eintr-b725a950/` (`sha256sum -c SHA256SUMS` first; stage its `bootloader-live.efi` with the image). "
"(1) seconds from power-on to `redox login:`; "
"(2) `bash <payload>/killtest-pi.sh <redox-rpi clone> <Pi address> <devsh port> <serial log file>`; its output into the report. It sends `kill -s CONT` to each daemon (ptyd last), checks they all still run, reads 1 MiB raw from `/scheme/disk.mmc/0p0` (read only), checks devsh still answers and counts new `panicked` lines on serial. "
"(3) `regression-set.py` from the same branch, as usual. "
"Pass: `alive after SIGCONT: N of N`, sd card read 1048576 bytes, devsh after ok, 0 new panics, regression set as main. "
"QEMU: 7 of 7 alive, 0 panics; the unfixed image lost all 7. | Architect | queued |\n")
first=re.search(r'^\| \d+ \|', s, re.M)
s=s[:first.start()]+row+s[first.start():]
open(p,'w').write(s); print(n)
