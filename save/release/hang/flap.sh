#!/bin/bash
cd ~/rpi-project/release/hang; while [ -d /proc/1152147 ]; do sleep 3; done
RC="card=$HOME/redox-rpi-rel/keep/rc1-0101/redox-rpi-v0.10.1-rc1.img"
python3 -u hang4.py flap-rc flap=1 pkgs=rpi-desktop stall=600 "$RC" "src=flat https://github.com/redox-rpi/pkg/releases/download/v0.10.0" > out-flap-rc.txt 2>&1
python3 -u hang4.py flap-old flap=1 pkgs=rpi-desktop stall=600 > out-flap-old.txt 2>&1
