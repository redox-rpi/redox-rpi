#!/usr/bin/env bash
# commit-as.sh PATCH: commit the work tree with the patch's author, date and message
set -e
P=$1; T=$(mktemp -d)
git mailinfo $T/msg $T/diff < "$P" > $T/info
a=$(sed -n 's/^Author: //p' $T/info); e=$(sed -n 's/^Email: //p' $T/info); d=$(sed -n 's/^Date: //p' $T/info); s=$(sed -n 's/^Subject: //p' $T/info)
{ echo "$s"; echo; cat $T/msg; } > $T/full
git add -A
GIT_AUTHOR_NAME="$a" GIT_AUTHOR_EMAIL="$e" GIT_AUTHOR_DATE="$d" git -c user.name=stephan-xyz -c user.email=stephan@zehrer.xyz commit -q -F $T/full
git log --oneline -1
