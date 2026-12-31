set -e -o pipefail
F=~/rpi-project/firmware; cd $F
[ -d rpi-open-firmware ] || git clone -q https://github.com/redox-rpi/rpi-open-firmware.git
cd rpi-open-firmware; git fetch -q origin card-minimal-56; git checkout -q -B card-minimal-56 FETCH_HEAD; git log --oneline -1 | cat
cd $F/redox-rpi; git status --short | head -3; git log --oneline -1 | cat
export PATH=$HOME/.cargo/bin:$PATH CROSS_COMPILE=$HOME/rpi-open-firmware/toolchains/prefix/bin/vc4-elf-
nice -n 19 $F/rpi-open-firmware/redox-rpi/build-rof-card.sh --redox $F/redox-rpi --minimal --version 20261226-pr1643 --out $F/cards/pr1643 2>&1 | tail -25
ls -la $F/cards/pr1643; cat $F/cards/pr1643/*.rof-card.txt
I=$(ls $F/cards/pr1643/*.img | head -1); cd $F && python3 qfix.py $I pr1643
echo FIN
