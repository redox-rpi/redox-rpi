import sys,os
C=os.path.expanduser("~/redox-rpi-rel")
sys.argv=["x","hold","card="+C+"/keep/own0100/my-card.img"]; src=open("hang3.py").read(); exec(src[:src.index("\nq=Q(); q.login()")])
q=Q(); q.login()
out(q.run("cat /etc/pkg/hold; sha256sum /usr/lib/libc.so; for p in base base-initfs bootloader kernel relibc pkgutils; echo $p >> /tmp/hold; end; cp /tmp/hold /etc/pkg/hold; cat /etc/pkg/hold"))
out(q.run("pkg --yes update &> /tmp/u.txt; cat /tmp/u.txt | tail -n 14; sha256sum /usr/lib/libc.so",300)); q.kill(); os.remove(card); out("HANG-END")
