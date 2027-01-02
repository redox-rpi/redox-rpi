"""Boot one clk-v0100 image in QEMU raspi3b, run the ack check of test 1139 over the USB network card."""
import subprocess,sys,os,re,time
C=os.path.expanduser("~/redox-rpi-rel"); n=sys.argv[1]; port=sys.argv[2]; K=f"{C}/keep/{n}"
a=subprocess.Popen(["python3",K+"/ack-clock.py",port,"30"],stdout=subprocess.PIPE,text=True)
r=subprocess.run([C+"/scripts/qemu-raspi3b.sh","--image",K+"/harddrive.img","--usb-net","--timeout","240","--run","sleep 15; head -8 /etc/issue; cat /etc/redox-rpi-release; ls /usr/bin/nc /usr/bin/net-setup /usr/bin/curl",
 "--run",f"nc 10.0.2.2:{port} < /scheme/null > /scheme/null; echo NC-END"],capture_output=True,text=True,env=dict(os.environ,DEVSH_PORT="13523",SSH_PORT="13522"),cwd=C)
print(n,"qemu",r.returncode); time.sleep(1); print("ack:",a.stdout.read() if a.poll() is not None else "no connection"); a.kill()
t=open(C+"/images/qemu-test.log",errors="replace").read(); t=re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]|\r","",t)
print("\n".join(l[:140] for l in t.split("\n") if re.search(r"redox-rpi v|BUILD|usr/bin/|bcm2835-sdiod|netstack:",l))[:1800]); print("bad",len(re.findall(r"(?i)panicked|UNHANDLED|EXCEPTION RAISED",t)))
