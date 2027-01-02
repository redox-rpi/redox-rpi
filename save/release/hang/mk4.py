s=open("hang3.py").read()
a="monitor(q)\nif scen in"; assert s.count(a)==1
s=s.replace(a,"""monitor(q)
if "flap" in o:
    q.run("echo 'for i in 1..=400; sleep 3; echo 0.0.0.0/0 > /scheme/netcfg/route/rm; sleep "+o["flap"]+"; echo \\\\"default via 10.0.2.2\\\\" > /scheme/netcfg/route/add; end' > /tmp/flap; cat /tmp/flap")
    q.send("ion /tmp/flap &"); time.sleep(2)
if scen in""".replace('\\\\"','\\"'))
open("hang4.py","w").write(s)
