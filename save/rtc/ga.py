# ga.py <tag> <image> <direct dir or -> <command file>: boot, log in, run each line; lines "@Enter", "@sleep N" are special
import os,pty,re,subprocess,sys,time,select,signal
tag,image,direct,cmds=sys.argv[1:5]
R=os.path.expanduser("~/rpi-project/rtc/guide/redox-rpi"); S=os.path.expanduser("~/rpi-project/scratch/rtc/")
log=open(S+tag+".raw","wb"); m,s=pty.openpty()
a=["scripts/qemu-raspi3b.sh","--usb-net","--image",image,"--monitor",S+"ga.sock"]+([] if direct=="-" else ["--direct",direct])
q=subprocess.Popen(a,cwd=R,stdin=s,stdout=s,stderr=s,env=dict(os.environ,DEVSH_PORT="12398",SSH_PORT="12298"),preexec_fn=os.setsid)
signal.signal(signal.SIGTERM,lambda *_:sys.exit(1))
buf=b""
def pump(t):
    global buf
    if select.select([m],[],[],t)[0]:
        d=os.read(m,65536); buf+=d; log.write(d); log.flush()
def until(p,t):
    global buf
    e=time.time()+t
    while time.time()<e:
        x=re.search(p,buf)
        if x: o=buf[:x.end()]; buf=buf[x.end():]; return o
        pump(1)
    print("TIMEOUT",p); print(buf[-1500:].decode(errors="replace")); sys.exit(2)
def show(o):
    o=re.sub(rb"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07",b"",o).decode(errors="replace").replace("\r","\n"); last=None
    for l in o.split("\n"):
        if ":~# " in l or 'MA""RK' in l or not l.strip() or "%]" in l or "\u23ce" in l or l==last: continue
        print("  "+l[:230]); last=l
    sys.stdout.flush()
n=0
try:
    if direct=="-": until(rb"Arrow keys and enter",300); os.write(m,b"\r")
    until(rb"login:",900); os.write(m,b"root\r"); until(rb"assword:",60); os.write(m,b"password\r"); time.sleep(40)
    for c in open(cmds).read().splitlines():
        if not c.strip(): continue
        if c.startswith("@sleep"): time.sleep(int(c.split()[1])); continue
        if c.startswith("@shot"): subprocess.run(["python3","-c","import socket,sys,time;k=socket.socket(socket.AF_UNIX);k.connect(sys.argv[1]);k.sendall(('screendump '+sys.argv[2]+'\\n').encode());time.sleep(3)",S+"ga.sock",S+c.split()[1]]); continue
        if c.startswith("@keys"): subprocess.run(["python3","-c","import socket,sys,time;k=socket.socket(socket.AF_UNIX);k.connect(sys.argv[1])\nfor x in sys.argv[2:]: k.sendall(('sendkey '+x+'\\n').encode());time.sleep(.25)",S+"ga.sock"]+c.split()[1:]); continue
        n+=1; print("### "+c,flush=True); os.write(m,(c+"\r").encode()); time.sleep(.5); os.write(m,b'echo "MA""RK%d $?"\r'%n); show(until(rb"MARK%d \d+"%n,900))
    print("ALL DONE")
finally:
    for p in subprocess.run(["pgrep","-s",str(q.pid)],capture_output=True,text=True).stdout.split(): os.kill(int(p),15)
