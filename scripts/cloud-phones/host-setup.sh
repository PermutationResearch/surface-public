#!/bin/sh
# Prepares a rented Ubuntu server to run Android phones in containers
# (Redroid), following the Redroid README's quick start. Run it on the server,
# as root. It installs Docker and adb and loads the binder and ashmem modules
# that Android needs from the host's kernel.
set -eu
[ "$(id -u)" = 0 ] || { echo "Run this as root on the server." >&2; exit 1; }
. /etc/os-release
[ "$ID" = ubuntu ] || echo "Redroid's quick start is written for Ubuntu; this is $ID. Its deploy guide has steps for others." >&2
apt-get update
apt-get install -y docker.io adb "linux-modules-extra-$(uname -r)"
modprobe binder_linux devices="binder,hwbinder,vndbinder"
# Newer kernels replaced ashmem with memfd, which Redroid also accepts.
modprobe ashmem_linux 2>/dev/null || echo "No ashmem module; Redroid uses memfd on this kernel."
# Load them again after a restart.
printf 'binder_linux\nashmem_linux\n' > /etc/modules-load.d/redroid.conf
printf 'options binder_linux devices=binder,hwbinder,vndbinder\n' > /etc/modprobe.d/redroid.conf
# Redroid's guide asks for SELinux to be off where it is on.
command -v setenforce >/dev/null && setenforce 0 || true
grep -q binder /proc/filesystems || ls /dev/binder* >/dev/null 2>&1 || { echo "binder is not there; see Redroid's deploy guide." >&2; exit 1; }
echo "Ready: $(nproc) cores, $(free -g | awk '/Mem:/ {print $2}') GB of memory, $(uname -m), kernel $(uname -r)."
