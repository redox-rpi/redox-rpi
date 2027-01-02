"""v0.10.1 plan: pkg update on an installed v0.10.0 card, from a set that is v0.10.0 with base replaced."""
import sys
kind=sys.argv[1]; sys.argv=["grow.py","class","8",kind]
src=open("grow.py").read(); exec(src[:src.index('\nif mode == "normal"')])
import subprocess
REL=C+"/keep/rel-0100/redox-rpi-v0.10.0.img"; V=H+"/rpi-project/release/v0101" if "H" in globals() else os.path.expanduser("~/rpi-project/release/v0101")
card=W+"/run.img"; sh(f"cp {REL} {card}; chmod u+w {card}; truncate -s 8G {card}")
part(REL,1,W+"/p1b"); sh(f"rm -rf {W}/f; mkdir {W}/f; mcopy -s -n -i {W}/p1b ::/ {W}/f/")
port={"fresh":8181,"full":8182,"reboot":8183}[kind]
srv=subprocess.Popen(["python3","-m","http.server",str(port),"--bind","127.0.0.1","--directory",V+"/pkg-0101"],stdout=open(W+"/http.log","w"),stderr=subprocess.STDOUT)
try:
    q=Q(net=True); q.login(); time.sleep(40); out(q.run("df -h /; ls -l /usr/bin/netstack; b3sum /usr/bin/netstack; sha256sum /usr/bin/netstack"))
    if kind!="fresh":
        out(q.run("pkg --yes install rpi-desktop rpi-games &> /tmp/i.txt; echo INSTALL $?; tail -1 /tmp/i.txt; df -h /",1500))
        if kind=="reboot": q.send("reboot"); q.login(); time.sleep(40); out(q.run("df -h /"))
    out(q.run("pkg --yes update &> /tmp/u0.txt; echo UPDATE-OLD-SOURCE $?; tail -4 /tmp/u0.txt",900))
    out(q.run(f"echo 'flat http://10.0.2.2:{port}' > /etc/pkg.d/40_redox-rpi; echo base 10.0.2.2 > /etc/pkg/hold; for p in base-initfs bootloader kernel relibc pkgutils; echo $p 10.0.2.2 >> /etc/pkg/hold; end; cat /etc/pkg/hold /etc/pkg.d/40_redox-rpi"))
    out(q.run("pkg --yes update &> /tmp/u.txt; echo UPDATE $?; tail -25 /tmp/u.txt; df -h /; sha256sum /usr/bin/netstack",1500))
    q.send("reboot"); i=q.pos; q.login(); time.sleep(40)
    out(q.run("df -h /; sha256sum /usr/bin/netstack; cat /etc/issue | head -3; ping -c 2 10.0.2.2; curl -sSI http://10.0.2.2:%d/repo.toml | head -1; pkg --yes update &> /tmp/u2.txt; echo UPDATE-AGAIN $?; tail -3 /tmp/u2.txt"%port,900)); out("bad lines",bad(q.t)); q.kill()
finally: srv.kill()
out("UPD-END")
