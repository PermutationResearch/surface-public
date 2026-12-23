#!/bin/sh
# How long each phone took to start, as ./phones.sh start noted it, and how much
# it uses now, as CSV. Run it on the server. Open an app on the phones first for
# numbers closer to real work.
set -eu
echo "phone,seconds to start,memory used,cpu"
for name in $(docker ps --filter label=surface=phone --format '{{.Names}}'); do
  seconds=$(docker exec "$name" cat /data/local/tmp/surface-start 2>/dev/null) || seconds=unknown
  stats=$(docker stats --no-stream --format '{{.MemUsage}},{{.CPUPerc}}' "$name" | sed 's/ \/ [^,]*//')
  echo "$name,$seconds,$stats"
done
echo "server: $(nproc) cores, $(free -m | awk '/Mem:/ {print $3 " of " $2}') MB used"
