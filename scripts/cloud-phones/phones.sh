#!/bin/sh
# Starts, lists and stops Android phones in containers on this server.
#   ./phones.sh start 4     four phones, adb on 127.0.0.1:5555 to :5558. Waits until
#                           they are up and keeps for measure.sh how long that took.
#   ./phones.sh list
#   ./phones.sh stop        all of them, with their data
# adb listens on this server only: Redroid's README warns not to put it on a
# public network. Reach it from your computer through tunnel.sh.
set -eu
IMAGE=${REDROID_IMAGE:-redroid/redroid:14.0.0_64only-latest}
MEMORY=${PHONE_MEMORY:-2g}
CPUS=${PHONE_CPUS:-2}
# Seconds that all of them together get to start.
LIMIT=${PHONE_START_LIMIT:-600}
# On what is made here, as others on this server may use the same names.
LABEL=surface=phone
case ${1:-} in
start)
  count=${2:?how many phones}
  i=0
  began=$(date +%s)
  while [ "$i" -lt "$count" ]; do
    port=$((5555 + i))
    docker volume create --label "$LABEL" "phone-$i" >/dev/null
    if [ "$(docker volume inspect --format '{{index .Labels "surface"}}' "phone-$i")" != phone ]; then
      echo "phone-$i: there is a volume by this name that was not made here" >&2; exit 1
    fi
    docker run -d --rm --privileged --name "phone-$i" --label "$LABEL" \
      --memory "$MEMORY" --cpus "$CPUS" \
      -v "phone-$i:/data" -p "127.0.0.1:$port:5555" \
      "$IMAGE" androidboot.redroid_width=1080 androidboot.redroid_height=2400 androidboot.redroid_dpi=420 >/dev/null
    echo "phone-$i on 127.0.0.1:$port"
    i=$((i + 1))
  done
  i=0
  late=0
  while [ "$i" -lt "$count" ]; do
    # In one shell on the phone, so that each notes its own time while others wait.
    # A phone that kept its data still has the time of its last start.
    docker exec "phone-$i" rm -f /data/local/tmp/surface-start &&
      docker exec -d "phone-$i" sh -c "until [ \"\$(getprop sys.boot_completed)\" = 1 ]; do sleep 1; done; echo \$((\$(date +%s) - $began)) > /data/local/tmp/surface-start" ||
      { echo "phone-$i: it stopped as it started" >&2; late=1; }
    i=$((i + 1))
  done
  i=0
  while [ "$i" -lt "$count" ] && [ "$late" = 0 ]; do
    if seconds=$(docker exec "phone-$i" cat /data/local/tmp/surface-start 2>/dev/null); then
      echo "phone-$i started in $seconds s"
      i=$((i + 1))
    elif [ $(($(date +%s) - began)) -ge "$LIMIT" ]; then
      echo "phone-$i: it did not start in $LIMIT s" >&2; late=1
    else
      sleep 2
    fi
  done
  exit "$late" ;;
list)
  docker ps --filter label="$LABEL" --format '{{.Names}} {{.Status}} {{.Ports}}' ;;
stop)
  phones=$(docker ps -a --filter label="$LABEL" --format '{{.Names}}')
  for name in $phones; do
    docker stop "$name" >/dev/null || true
    docker rm -f "$name" >/dev/null 2>&1 || true  # one that never started
  done
  # A phone's data outlives it, as after a restart of the server.
  data=$(docker volume ls -q --filter label="$LABEL")
  left=0
  for name in $data; do
    tries=1
    # Docker may need a moment to let go of it.
    until why=$(docker volume rm "$name" 2>&1); do
      if [ "$tries" -ge 10 ]; then
        echo "$name: could not wipe its data: $why" >&2; left=1
        continue 2
      fi
      sleep 1; tries=$((tries + 1))
    done
    echo "stopped $name and wiped its data"
  done
  exit "$left" ;;
*)
  echo "usage: $0 start N | list | stop" >&2; exit 2 ;;
esac
