import re,sys
b=open(sys.argv[1],"rb").read()
o=re.sub(rb"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07",b"",b).decode(errors="replace").replace("\r","\n")
last=None
for l in o.split("\n"):
    if re.search(sys.argv[2],l) and "MA\"\"RK" not in l and l!=last: print(l[:400]); last=l
