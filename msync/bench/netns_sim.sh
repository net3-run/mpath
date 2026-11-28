#!/usr/bin/env bash
# Reproduces a lossy high-RTT WAN inside two Linux network namespaces on one
# host. Runs msync push and an rsync push over a shaped TCP daemon.
set -euo pipefail

BIN=${BIN:-$(command -v msync || true)}
: "${BIN:?set BIN to a Linux msync binary}"
SRC=${SRC:-/tmp/msync-bench/corpus/s1_incomp.tar.xz}
WORK=${WORK:-/tmp/msync-sim}
DELAY_MS=${1:-50}
LOSS_PCT=${2:-1}
CC_MODE=${CC_MODE:-highspeed}
PORTS=${PORTS:-4}
RATE=${RATE:-}
netem_opts=(delay "${DELAY_MS}ms" loss "${LOSS_PCT}%")
if [ -n "$RATE" ]; then
  netem_opts+=(rate "$RATE")
fi
NS_C=simc
NS_S=sims
IP_C=10.200.0.1
IP_S=10.200.0.2
UDP_PORT=60000
RSYNC_PORT=60050

cleanup() {
  sudo ip netns del "$NS_C" 2>/dev/null || true
  sudo ip netns del "$NS_S" 2>/dev/null || true
  sudo pkill -f "^$BIN (serve|push)" 2>/dev/null || true
  sudo pkill -f "rsync --daemon.*$WORK/rsyncd.conf" 2>/dev/null || true
}
trap cleanup EXIT

cleanup
sleep 0.3
mkdir -p "$WORK"
if [ ! -w "$WORK" ]; then
  sudo chown "$(id -u):$(id -g)" "$WORK"
fi
sudo ip netns add "$NS_C"
sudo ip netns add "$NS_S"
VC=veth-c-$(( $$ % 10000 ))
VS=veth-s-$(( $$ % 10000 ))
sudo ip link add "$VC" type veth peer name "$VS"
sudo ip link set "$VC" netns "$NS_C"
sudo ip link set "$VS" netns "$NS_S"
for ns in "$NS_C" "$NS_S"; do
  sudo ip netns exec "$ns" ip link set lo up
done
sudo ip netns exec "$NS_C" ip addr add "$IP_C/24" dev "$VC"
sudo ip netns exec "$NS_S" ip addr add "$IP_S/24" dev "$VS"
sudo ip netns exec "$NS_C" ip link set "$VC" up
sudo ip netns exec "$NS_S" ip link set "$VS" up
sudo ip netns exec "$NS_C" tc qdisc add dev "$VC" root netem "${netem_opts[@]}"
sudo ip netns exec "$NS_S" tc qdisc add dev "$VS" root netem "${netem_opts[@]}"
sudo ip netns exec "$NS_C" ping -c 1 -W 2 "$IP_S" >/dev/null

wait_listen() {
  local log=$1
  for _ in $(seq 1 100); do
    if sudo grep -q "listening on" "$log" 2>/dev/null; then
      return 0
    fi
    sleep 0.1
  done
  sudo cat "$log" || true
  return 1
}

sudo rm -rf "$WORK/dst"
sudo mkdir -p "$WORK/dst"
: | sudo tee "$WORK/srv.log" >/dev/null
timeout 60 sudo ip netns exec "$NS_S" "$BIN" serve "$WORK/dst" --listen "$IP_S:$UDP_PORT" \
  --ports "$PORTS" --once --insecure-dev-secret --no-gitignore --cc "$CC_MODE" \
  --json >"$WORK/srv.log" 2>&1 &
wait_listen "$WORK/srv.log"
t0=$(date +%s%N)
set +e
sudo ip netns exec "$NS_C" "$BIN" push "$SRC" "$IP_S:$UDP_PORT" \
  --ports "$PORTS" --insecure-dev-secret --no-gitignore --cc "$CC_MODE" \
  --json 2>"$WORK/cli.err" | tee "$WORK/cli.json"
msync_rc=${PIPESTATUS[0]}
set -e
t1=$(date +%s%N)
echo "msync cc=$CC_MODE ports=$PORTS wall=$(( (t1 - t0) / 1000000 ))ms"
if [ "$msync_rc" -ne 0 ]; then
  echo "msync failed rc=$msync_rc" >&2
fi
wait || true

sudo rm -rf "$WORK/rsync-dst"
sudo mkdir -p "$WORK/rsync-dst"
sudo tee "$WORK/rsyncd.conf" >/dev/null <<EOF
use chroot = no
uid = root
gid = root
[bench]
path = $WORK/rsync-dst
read only = no
EOF
sudo ip netns exec "$NS_S" rsync --daemon --no-detach --address="$IP_S" \
  --config="$WORK/rsyncd.conf" --port="$RSYNC_PORT" >"$WORK/rsyncd.log" 2>&1 &
RSYNC_PID=$!
for _ in $(seq 1 50); do
  if sudo ip netns exec "$NS_S" ss -ltn 2>/dev/null | grep -q ":$RSYNC_PORT "; then
    break
  fi
  sleep 0.1
done
t0=$(date +%s%N)
set +e
sudo ip netns exec "$NS_C" rsync -a "$SRC" "rsync://$IP_S:$RSYNC_PORT/bench/" \
  2>"$WORK/rsync.err"
rsync_rc=$?
set -e
t1=$(date +%s%N)
echo "rsync wall=$(( (t1 - t0) / 1000000 ))ms"
if [ "$rsync_rc" -ne 0 ]; then
  echo "rsync failed rc=$rsync_rc" >&2
fi
sudo kill "$RSYNC_PID" 2>/dev/null || true

echo "--- msync telemetry"
sudo grep -E '^(msync ok|\{)' "$WORK/cli.json" 2>/dev/null | tail -1 || true
