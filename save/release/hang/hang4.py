#!/usr/bin/env python3
"""pkg install on the published v0.10.0 card in QEMU. hang.py <name> [key=value]...
ram=1024|512  loss=<percent, guest->net>,<percent, net->guest>  card=<img>  src=<pkg source line>  limit=<s>  stall=<s>
scen=fresh | abort (Ctrl-C while ri-li is extracted, then again) | cut (power cut there, boot, again) | full:<MB to leave free>"""
import os, re, random, shutil, socket, struct, subprocess, sys, threading, time
R=os.path.expanduser("~/rpi-project/release/hang"); C=os.path.expanduser("~/redox-rpi-rel")
name=sys.argv[1]; o=dict(a.split("=",1) for a in sys.argv[2:]); ram=o.get("ram","1024"); scen=o.get("scen","fresh")
W=f"{R}/run-{name}"; shutil.rmtree(W,ignore_errors=True); os.makedirs(W+"/f"); CARD=o.get("card",R+"/gh/redox-rpi-v0.10.0-pi3bplus.img")
sh=lambda c: subprocess.run(c,shell=True,check=True,capture_output=True,text=True).stdout
T0=time.time(); L=open(W+"/log","w")
def out(*a):
    x=f"{time.time()-T0:7.1f} "+" ".join(map(str,a)); print(x,flush=True); L.write(x+"\n"); L.flush()
card=W+"/run.img"; sh(f"cp --sparse=always {CARD} {card}; chmod u+w {card}; truncate -s 8G {card}; dd if={CARD} of={W}/p1 bs=512 skip=2048 count=129024 status=none; mcopy -s -n -i {W}/p1 ::/ {W}/f/")
stats={"rx":[0,0],"tx":[0,0]}; lossp=[float(x) for x in o["loss"].split(",")] if "loss" in o else None; lossy=False; arm=[]; trace=[]; skip=[int(o.get("skip","0"))]
def relay(d,p):
    a,b=(socket.socket(socket.AF_UNIX) for _ in "ab")
    for s,q in ((a,"o"),(b,"i")):
        for _ in range(200):
            try: s.connect(f"{W}/{d}{q}"); break
            except OSError: time.sleep(0.05)
    f=a.makefile("rb"); rnd=random.Random(name+d)
    while True:
        h=f.read(4)
        if len(h)<4: return
        k=f.read(struct.unpack(">I",h)[0]); stats[d][0]+=1
        if d=="rx" and arm and arm[0]>0 and k[12:14]==b"\x08\x00" and k[23]==6:
            ihl=(k[14]&15)*4; tot=struct.unpack(">H",k[16:18])[0]; th=(k[14+ihl+12]>>4)*4
            if tot-ihl-th>0 and len(trace)<14: trace.append((round(time.time()-T0,1),tot-ihl-th,k[14+20-4:14+20][0]))
            if tot-ihl-th>0 and skip[0]>0: skip[0]-=1
            elif tot-ihl-th>0: arm[0]-=1; stats[d][1]+=1; out("   dropped one frame with",tot-ihl-th,"bytes to port",struct.unpack(">H",k[14+ihl+2:14+ihl+4])[0]); continue
        if lossy and rnd.random()*100<p: stats[d][1]+=1; continue
        try: b.sendall(h+k)
        except OSError: return
class Q:
    def __init__(s):
        a=["qemu-system-aarch64","-M","raspi3b","-m","1024","-smp","4","-kernel",W+"/f/kernel8.img","-initrd",W+"/f/initramfs","-dtb",C+"/images/qemu-3bp.dtb" if ram=="1024" else R+"/qemu-3bp-512.dtb",
           "-append",open(W+"/f/cmdline.txt").read().strip(),"-drive",f"file={card},if=sd,format=raw","-display","none","-monitor","none","-usb","-device","usb-kbd","-serial","stdio","-netdev","user,id=n","-device","usb-net,netdev=n"]
        if lossp:
            for x in ("rxo","rxi","txo","txi"):
                if os.path.exists(f"{W}/{x}"): os.remove(f"{W}/{x}")
                a+=["-chardev",f"socket,id={x},path={W}/{x},server=on,wait=off"]
            # QEMU walks the rx filters backwards
            a+=["-object","filter-redirector,id=f1,netdev=n,queue=rx,indev=rxi","-object","filter-redirector,id=f2,netdev=n,queue=rx,outdev=rxo",
                "-object","filter-redirector,id=f3,netdev=n,queue=tx,outdev=txo","-object","filter-redirector,id=f4,netdev=n,queue=tx,indev=txi"]
        s.t="";s.pos=0;s.ev=[];s.log=open(W+"/serial.log","a")
        s.p=subprocess.Popen(a,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.STDOUT); os.set_blocking(s.p.stdout.fileno(),False)
        if lossp:
            for d,p in zip(("rx","tx"),lossp): threading.Thread(target=relay,args=(d,p),daemon=True).start()
    def pump(s):
        d=s.p.stdout.read()
        if d: d=d.decode(errors="replace"); s.log.write(d); s.log.flush(); d=re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]|\x1b\][^\a]*\a","",d); s.ev.append((time.time()-T0,d)); s.t+=d
    def wait(s,rx,timeout=300):
        end=time.time()+timeout
        while time.time()<end:
            s.pump(); m=re.compile(rx).search(s.t,s.pos)
            if m: s.pos=m.end(); return m
            if s.p.poll() is not None: raise SystemExit(f"qemu ended waiting for {rx}")
            time.sleep(0.02)
        return None
    def send(s,x,e="\r"): s.p.stdin.write((x+e).encode()); s.p.stdin.flush()
    def login(s):
        assert s.wait("redox login:",400); time.sleep(3); s.send("root"); s.wait("assword"); time.sleep(2); s.send("password"); s.wait("root:"); time.sleep(25)
    def run(s,c,timeout=120):
        i=s.pos; s.send(c+"; echo DONE-$((40 + 2))"); ok=s.wait("DONE-42",timeout); x=s.t[i:s.pos if ok else None].replace("\r","\n"); x=x[x.rfind("40 + 2))")+8:]
        return re.sub(r"\n+","\n",x).strip()+("" if ok else "  <TIMEOUT>")
    def kill(s): s.p.kill(); s.p.wait(); s.log.write("\n### power cut\n")
def monitor(q):
    q.run("echo 'while true; df -k / > /scheme/debug; sleep 10; end' > /tmp/mon"); q.send("ion /tmp/mon &"); time.sleep(3)
DF=re.compile(r"(?:Path +Size +Used +Free +Use%\s*)?/ +(\d+) +(\d+) +(\d+) +\d+%\s*")
def install(q,stop=None):
    """runs the command; returns 'done', 'stop', 'stalled' or 'limit'"""
    global lossy
    limit=float(o.get("limit",2400)); stall=float(o.get("stall",420)); lossy=bool(lossp)
    q.pump(); e0=len(q.ev); c0=len(q.t); q.send("pkg install "+o.get("pkgs","rpi-desktop rpi-games")); ("drop" in o and o["drop"]=="start" and arm.append(int(o.get("n","1")))); t0=time.time(); r=None; phase="";pt=t0; seen=c0; last=t0; gap=(0,""); low=10**9; lowat=""; yes=False; acc=""; maxgap={}
    while True:
        q.pump(); now=time.time()
        new=q.t[seen:]; seen=len(q.t)
        if new:
            acc=(acc+new)[-3000:]
            for m in DF.finditer(acc):
                fr=int(m[3])
                if fr<low: low=fr; lowat=phase
            acc2=DF.sub("",new)
            if re.sub(r"[\sPath|Size|Used|Free|Use/\d%]|redox","",acc2) or re.search(r"\d+/\d+",acc2):
                g=now-last
                if g>maxgap.get(phase,0): maxgap[phase]=round(g,1)
                last=now
            for m in re.finditer(r"(Fetching|Downloading|Extracting|Committing|Aborting|Checking) +([A-Za-z]\S*)|(Download complete|Commit complete|Commit incomplete|aborted)|((?i:error|no space|panicked)[^\r\n]{0,160})",new):
                p=f"{m[1]} {m[2]}" if m[1] else (m[3] or "!! "+m[4])
                if m[1]=="Fetching": p="Fetching"
                if p!=phase:
                    if now-pt>3 or p[0]=="!" or not m[1]: out(f"   {phase or 'start'}: {now-pt:.1f} s; now {p}; free {low if low<10**9 else '?'} KB lowest so far")
                    phase=p; pt=now
                    if "drop" in o and p==o["drop"] and not arm: arm.append(int(o.get("n","1")))
        if not yes and re.search(r"(?i)proceed|continue|\[Y/n\]",q.t[c0:]): yes=True; out("   prompt after",round(now-t0,1),"s:",re.sub(r"\s+"," ",q.t[c0:][-120:])); q.send("y")
        tail=DF.sub("",q.t[c0:][-3000:])[-400:]
        if yes and re.search(r"root:\S*~?#? *$",re.sub(r"[\x00-\x1f⏎]+"," ",tail).rstrip()) and now-t0>15: r="done"; break
        if stop and re.match(stop[0],phase) and now-pt>stop[1]: r="stop"; break
        if "retry with curl" in tail: r="asks for curl"; break
        if "until" in o and arm and arm[0]==0 and re.match(o["until"],phase): r="went on"; break
        if now-last>stall: r="stalled"; break
        if now-t0>limit: r="limit"; break
        time.sleep(0.02)
    body=re.sub(r"[ \r]{3,}","  ",DF.sub("",q.t[c0:])); L.write("RAW-END "+body[-3000:]+"\n")
    out(f"-> {r} (data frames from the guest after the trigger: {trace}) after {now-t0:.0f} s, phase {phase}, lowest free {low} KB in '{lowat}', longest time without any change on the screen: {sorted(maxgap.items(),key=lambda x:-x[1])[:4]}, relay {stats if lossp else '-'}")
    out("   screen end:",repr(re.sub(r"\s+"," ",body[-500:]))); lossy=False; return r
q=Q(); q.login(); out(name,o,"boot done;",q.run("cat /etc/redox-rpi-release | grep BUILD_ID; free; df -k /; cat /etc/pkg.d/40_redox-rpi"))
if "src" in o: q.run(f"echo '{o['src']}' > /etc/pkg.d/40_redox-rpi")
if scen.startswith("full:"):
    out(q.run(f"dd if=/dev/urandom of=/home/root/fill bs=1048576 count={128-int(scen[5:])}; df -k /",600))
monitor(q)
if "flap" in o:
    q.run("echo 'for i in 1..=400; sleep 3; echo 0.0.0.0/0 > /scheme/netcfg/route/rm; sleep "+o["flap"]+"; echo \"default via 10.0.2.2\" > /scheme/netcfg/route/add; end' > /tmp/flap; cat /tmp/flap")
    q.send("ion /tmp/flap &"); time.sleep(2)
if scen in("abort","cut"):
    r=install(q,(o.get("at","Extracting ri-li"),float(o.get("after","2"))))
    if scen=="abort":
        q.send("\x03",""); time.sleep(5); q.send("",""); q.wait("root:",30)
    else:
        q.kill(); q=Q(); q.login(); monitor(q)
    out("after the first try:",q.run("df -k /; ls -l /tmp/pkg_download | wc -l; ls -a /usr/share /usr/bin /usr/lib | grep pkgar | wc -l; ls -a /usr/share/games/ri-li /usr/games 2>/dev/null | head",60))
r=install(q)
if r in("went on","asks for curl"): out("HANG-END"); q.kill(); os.remove(card); sys.exit()
if r!="done": out("   alive?",q.run("",20)); q.send("\x03",""); time.sleep(5)
out("end:",q.run("df -k /; ls /usr/bin/Ri_li /usr/bin/orbital; grep -c installed. /etc/pkg/packages.toml; ps | grep -E 'pkg|ion' | head; free",60))
out("bad lines",len(re.findall(r"(?i)panicked|kernel panic|UNHANDLED|EXCEPTION RAISED",q.t))); q.kill(); os.remove(card); out("HANG-END")
