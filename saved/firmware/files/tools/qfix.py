#!/usr/bin/env python3
"""Card image in a QEMU raspi3b card of 4 GiB: two boots with -no-reboot, files on root and data, sizes compared."""
import subprocess as sp, time, sys, os, socket, re, shutil, struct, hashlib
H=os.path.expanduser; card=sys.argv[1]; tag=sys.argv[2]; out=H(f"~/rpi-project/firmware/q-{tag}"); shutil.rmtree(out,True); os.makedirs(out); os.chdir(out)
sp.run(["cp","--sparse=always",card,"card.img"],check=True); print("image %d MiB, card 4096 MiB"%(os.path.getsize("card.img")>>20)); os.truncate("card.img",4<<30)
def parts(): return [(int(a),int(b)) for a,b in re.findall(r"start=\s*(\d+), size=\s*(\d+)",sp.run(["sfdisk","-d","card.img"],capture_output=True,text=True).stdout)]
def fs(st):
    with open("card.img","rb") as f: f.seek(st*512); ring=f.read(1<<20)
    h=[ring[i:i+4096] for i in range(0,len(ring),4096) if ring[i:i+8]==b"RedoxFS\0"]; h=max(h,key=lambda x:struct.unpack_from("<Q",x,40)[0]); return struct.unpack_from("<Q",h,32)[0]
def state(w):
    p=parts(); mbr=hashlib.sha256(open("card.img","rb").read(512)).hexdigest()[:12]; s=(p,[fs(a) for a,_ in p[1:]],mbr)
    print(f"{w}: partitions (MiB) {[b/2048 for _,b in p]}, RedoxFS (MiB) {[x/(1<<20) for x in s[1]]}, MBR {mbr}"); return s
st=parts()[0][0]
for f in ("kernel8.img","initramfs","cmdline.txt"): sp.run(["mcopy","-n","-o","-i",f"card.img@@{st*512}","::/"+f,"."],check=True)
shutil.copy(H("~/redox-rpi-stable/build/u-boot/dtb/bcm2837-rpi-3-b-plus.dtb"),"q.dtb"); sp.run(["fdtput","-t","s","q.dtb","/chosen","stdout-path","serial0:115200n8"],check=True)
ap=open("cmdline.txt").read().strip()
def boot(n,cmds):
    q=sp.Popen(["qemu-system-aarch64","-M","raspi3b","-smp","4","-m","1024","-kernel","kernel8.img","-initrd","initramfs","-dtb","q.dtb","-append",ap,"-drive","file=card.img,if=sd,format=raw","-no-reboot",
     "-usb","-device","usb-hub,bus=usb-bus.0,port=1","-device","usb-kbd,bus=usb-bus.0,port=1.1","-display","none","-serial",f"file:ser{n}.log","-serial","null","-monitor",f"unix:mon{n},server,nowait"],stderr=open("qemu.err","w"))
    log=lambda: open(f"ser{n}.log","rb").read().replace(b"\r",b"").decode(errors="replace") if os.path.exists(f"ser{n}.log") else ""
    t0=time.time()
    while "redox login:" not in log() and time.time()-t0<240 and q.poll() is None: time.sleep(.5)
    L=re.sub(r"\x1b\[[0-9;]*m","",log())
    print(f"boot {n}: "+("login after %.0f s"%(time.time()-t0) if "redox login:" in L else f"NO LOGIN, QEMU ended by itself: {q.poll() is not None} (a restart ends it)"))
    print(f"boot {n}: growfs lines:",[l for l in L.splitlines() if "growfs" in l] or "none"); bad=[l[:150] for l in L.splitlines() if re.search(r"\b(err|error|warn|warning|failed|not found|panic\w*|UNHANDLED)\b",l,re.I)]; print(f"boot {n}: error lines up to the login:",bad or "none")
    if q.poll() is not None: return False
    time.sleep(12); m=socket.socket(socket.AF_UNIX); m.connect(f"mon{n}"); time.sleep(.3)
    def mon(c): m.sendall((c+"\n").encode()); time.sleep(.12)
    for c in cmds:
        for ch in c+"\n": mon("sendkey "+{" ":"spc","\n":"ret","/":"slash","~":"shift-grave_accent",".":"dot",">":"shift-dot","-":"minus"}.get(ch,ch))
        time.sleep(4)
    mon("screendump s%d.ppm"%n); time.sleep(1)
    if q.poll() is None: print(f"boot {n}: QEMU still runs, no restart")
    for ch in "poweroff\n": mon("sendkey "+{"\n":"ret"}.get(ch,ch))
    t=time.time()
    while q.poll() is None and time.time()-t<60: time.sleep(.5)
    print(f"boot {n}: poweroff, QEMU exit {q.poll()}"); 
    if q.poll() is None: q.terminate(); q.wait()
    return True
a=state("before")
if boot(1,["pwd > keep.txt","echo root1 >> keep.txt","echo data1 > /scheme/data/keep.txt","df > df1.txt"]):
    b=state("after boot 1")
    boot(2,["cat keep.txt > seen.txt","cat /scheme/data/keep.txt >> seen.txt","df > df2.txt","echo data2 > /scheme/data/two.txt"])
    c=state("after boot 2"); print("sizes and MBR unchanged:",a==b==c)
else: state("after the restart")
for i,(x,n) in enumerate(parts()[1:]):
    f=f"p{i+2}.fs"; sp.run(["dd","if=card.img","of="+f,"bs=512",f"skip={x}",f"count={n}","status=none"]); os.mkdir("m%d"%i)
    r=sp.Popen([H("~/redox-rpi-stable/upstream/redox/build/fstools/bin/redoxfs"),f,"m%d"%i],stdout=-3,stderr=-3); time.sleep(2)
    for dp,_,fs_ in os.walk("m%d"%i):
        for g in fs_:
            if g in ("keep.txt","seen.txt","df1.txt","df2.txt","two.txt"): print(f"p{i+2}:{dp[2:]}/{g}:",open(os.path.join(dp,g)).read().strip().replace("\n"," | "))
    sp.run(["fusermount","-u","m%d"%i]); r.wait(); os.remove(f)
