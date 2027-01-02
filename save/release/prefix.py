"""#1252: every prefix of the writes of redoxfs-resize must leave a filesystem with all files, that can be grown again."""
import re, subprocess, os, hashlib, stat, time, sys, shutil
H=os.path.expanduser("~"); B=H+"/redox-rpi-rel/upstream/redox/build/fstools/bin"; G=H+"/rpi-project/release/grow"; W=G+"/prefix"; shutil.rmtree(W,ignore_errors=True); os.makedirs(W)
def sh(c,ok=True): r=subprocess.run(c,shell=True,capture_output=True,text=True); assert r.returncode==0 or not ok,(c,r.stderr[-500:]); return r
s,c=sh(f"partx -g -o START,SECTORS -n 2 {G}/card.img").stdout.split()
sh(f"dd if={G}/card.img of={W}/base bs=512 skip={s} count={c} conv=sparse status=none"); sh(f"truncate -s 8G {W}/base")
def cp(d): sh(f"cp --sparse=always {W}/base {d}")
def scan(img):
    m=W+"/m"; os.makedirs(m,exist_ok=True); f=subprocess.Popen([B+"/redoxfs",img,m],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    for _ in range(100):
        if os.path.ismount(m): break
        if f.poll() is not None: return None
        time.sleep(.1)
    else: f.kill(); return None
    r={}
    for d,_,fs in os.walk(m):
        for n in fs:
            p=os.path.join(d,n)
            if stat.S_ISREG(os.lstat(p).st_mode): r[os.path.relpath(p,m)]=hashlib.sha256(open(p,"rb").read()).hexdigest()
    sz=os.statvfs(m); size=sz.f_blocks*sz.f_frsize>>20; sh(f"fusermount -u {m}"); f.wait(30); return size,r
orig=scan(W+"/base"); print("base",orig[0],"MiB",len(orig[1]),"files",flush=True)
import struct
sh(f"gcc -shared -fPIC -O1 -o {W}/rec.so {H}/rpi-project/release/rec.c -ldl")
cp(W+"/t"); t=time.time(); sh(f"REC_T={W}/t REC_L={W}/tr LD_PRELOAD={W}/rec.so {B}/redoxfs-resize {W}/t max"); print("resize",round(time.time()-t,1),"s")
d=open(W+"/tr","rb").read(); i=0; ws=[]
while i<len(d): o,n=struct.unpack_from("<qq",d,i); ws.append((o,d[i+16:i+16+n])); i+=16+n
print(len(ws),"writes:",[(o,len(b)) for o,b in ws][:40])
cp(W+"/r")
for o,b in ws:
    with open(W+"/r","r+b") as f: f.seek(o); f.write(b)
print("replay equals the tool's result:",sh(f"cmp {W}/r {W}/t",False).returncode==0,flush=True)
bad=0; cases=[("prefix",k,None) for k in range(len(ws)+1)]+[("torn",k,512) for k in range(len(ws))]+[("only",k,None) for k in range(len(ws))]
for kind,k,cut in cases:
    cp(W+"/r")
    sel=ws[:k] if kind=="prefix" else ws[:k]+[(ws[k][0],ws[k][1][:cut])] if kind=="torn" else [ws[k]]
    with open(W+"/r","r+b") as f:
        for o,b in sel: f.seek(o); f.write(b)
    a=scan(W+"/r"); g=sh(f"{B}/redoxfs-resize {W}/r max",False).returncode; z=scan(W+"/r")
    ok=a and a[1]==orig[1] and g==0 and z and z[1]==orig[1] and z[0]>8000
    bad+=not ok; print(kind,k,"ok" if ok else "BAD","size",a and a[0],"after growing again",z and z[0],flush=True)
print("cases",len(cases),"bad",bad); shutil.rmtree(W)
