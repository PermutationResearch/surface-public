#!/bin/sh
# Starts, lists and stops Android phones in containers on this server.
#   ./phones.sh start 4     four phones, adb on 127.0.0.1:5555 to :5558
#   ./phones.sh list
#   ./phones.sh stop        all of them, with their data
# adb listens on this server only: Redroid's README warns not to put it on a
# public network. Reach it from your computer through tunnel.sh.
set -eu
IMAGE=${REDROID_IMAGE:-redroid/redroid:14.0.0_64only-latest}
MEMORY=${PHONE_MEMORY:-2g}
CPUS=${PHONE_CPUS:-2}
case ${1:-} in
start)
  count=${2:?how many phones}
  i=0
  while [ "$i" -lt "$count" ]; do
    port=$((5555 + i))
    docker run -d --rm --privileged --name "phone-$i" \
      --memory "$MEMORY" --cpus "$CPUS" \
      -v "phone-$i:/data" -p "127.0.0.1:$port:5555" \
      "$IMAGE" androidboot.redroid_width=1080 androidboot.redroid_height=2400 androidboot.redroid_dpi=420 >/dev/null
    echo "phone-$i on 127.0.0.1:$port"
    i=$((i + 1))
  done ;;
list)
  docker ps --filter name=phone- --format '{{.Names}} {{.Status}} {{.Ports}}' ;;
stop)
  for name in $(docker ps -a --filter name=phone- --format '{{.Names}}'); do
    docker stop "$name" >/dev/null && docker volume rm "$name" >/dev/null && echo "stopped $name and wiped its data"
  done ;;
*)
  echo "usage: $0 start N | list | stop" >&2; exit 2 ;;
esac
