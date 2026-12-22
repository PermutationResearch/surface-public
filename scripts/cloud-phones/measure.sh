#!/bin/sh
# How long each phone took to start and how much it uses, as CSV, after
# ./phones.sh start. Run it on the server. Open an app on the phones first for
# numbers closer to real work.
set -eu
echo "phone,seconds to start,memory used,cpu"
for name in $(docker ps --filter label=surface=phone --format '{{.Names}}'); do
  port=$(docker port "$name" 5555 | head -1 | cut -d: -f2)
  adb connect "127.0.0.1:$port" >/dev/null
  waited=0
  until [ "$(adb -s "127.0.0.1:$port" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; do
    [ "$waited" -ge 600 ] && break
    sleep 2; waited=$((waited + 2))
  done
  up=$(docker inspect -f '{{.State.StartedAt}}' "$name")
  seconds=$(( $(date +%s) - $(date -d "$up" +%s) ))
  stats=$(docker stats --no-stream --format '{{.MemUsage}},{{.CPUPerc}}' "$name" | sed 's/ \/ [^,]*//')
  echo "$name,$seconds,$stats"
done
echo "server: $(nproc) cores, $(free -m | awk '/Mem:/ {print $3 " of " $2}') MB used"
