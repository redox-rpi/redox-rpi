import sys
sys.argv=["x","search"]; src=open("hang3.py").read(); exec(src[:src.index("\nq=Q(); q.login()")])
q=Q(); q.login()
for c in ("pkg search rpi","pkg search rpi-desktop","pkg info rpi-desktop","pkg search nosuchthing"): out(c,"\n",q.run(c,200)[-1800:])
q.run("echo https://static.redox-os.org/pkg > /etc/pkg.d/40_redox-rpi; rm /etc/pkg/hold"); out("as a plain build:",q.run("cat /etc/pkg.d/*; echo n | pkg install rpi-desktop",200)[-900:]); q.kill(); os.remove(card); out("HANG-END")
