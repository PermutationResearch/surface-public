#!/bin/sh
# Run on your computer: brings the server's phones to this computer's adb over
# SSH, so Surface shows them next to the local ones and the phone agent can
# use them.  ./tunnel.sh user@server 4
set -eu
server=${1:?user@server}
count=${2:?how many phones}
forwards=""
i=0
while [ "$i" -lt "$count" ]; do
  local_port=$((15555 + i)); remote_port=$((5555 + i))
  forwards="$forwards -L $local_port:127.0.0.1:$remote_port"
  i=$((i + 1))
done
# shellcheck disable=SC2086
ssh -N -o ExitOnForwardFailure=yes $forwards "$server" &
tunnel=$!
trap 'kill $tunnel 2>/dev/null' EXIT INT TERM
sleep 3
i=0
while [ "$i" -lt "$count" ]; do
  adb connect "127.0.0.1:$((15555 + i))"
  i=$((i + 1))
done
echo "Connected. Leave this running; Ctrl-C closes the tunnel."
wait $tunnel
