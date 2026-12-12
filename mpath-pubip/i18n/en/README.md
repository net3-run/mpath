# Dual-Stack Public Address and Network Topology Probing

`mpath-pubip` provides asynchronous dual-stack public IPv4 / IPv6 probing, multi-source STUN behavior classification, BitTorrent IPv6 Mainline DHT cold start, and cross-platform disconnect-reconnect monitoring for multi-path NAT traversal.

It separates physical NIC public addresses, overlay network virtual addresses, and LAN private addresses: public address discovery uses quorum-based consensus voting across multiple providers from distinct ASNs to prevent single-node spoofing; overlays are auto-detected for Tailscale / WireGuard / ZeroTier, with `docker`, `clash`, and `198.18.0.0/15` excluded.

## Usage and Interface

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Start the background public address and system network change listener service
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Wait for the initial dual-stack STUN and BT DHT probes to reach quorum consensus
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

Dual-stack probing and keepalive service running inside the `hio` event loop:

- IPv4 and IPv6 probe concurrently and independently; an unavailable stack does not block the other;
- Hedged racer based on EWMA RTT with exponential cooldown, grouped voting per provider (`ConsensusTally`);
- Integrates `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE`, and cross-platform polling fallback); NIC or route changes trigger a refresh after a debounce window.

### `DhtProber` and Mirror Cold Start

Queries AAAA records of BitTorrent root nodes via DoH providers such as Alibaba and Tencent through [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), and sends BEP 32 / BEP 42 requests with `"want": ["n4", "n6"]`. When needed, fetches official Ubuntu `.torrent` files from Tsinghua TUNA or USTC mirrors, and cold-starts a local low-latency DHT network via IPv6 Tracker and BT `PORT` messages.

### Snapshot Reading and Cross-Core Replication

`current` provides thread-local, zero-allocation read of the latest snapshot.

`replica_channel()` creates an SPSC channel; `add_replica_tx(tx)` attaches the sender to the service and immediately pushes a copy of the current snapshot. `spawn_replica_listener(rx)` starts a mirror listener on a worker core, sharing public endpoints without relying on mutexes or atomic variables.

`trigger_refresh()` requests the background service to immediately initiate a probe.

## Feature Flags

Heavy dependencies are not enabled by default, so `bbb` and the core `msync` remain free of TLS overhead:

- `doh`: RFC 8484 DoH resolution, pulls in [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) and `hio`'s TLS / request stack;
- `dht`: BitTorrent Mainline DHT encoding / decoding; combined with `doh`, enables online probing;
- `mirror`: IPv6 DHT mirror cold start, implies `doh` and `dht`;
- `netmon`: Native network event monitoring via Linux `AF_NETLINK` / macOS `PF_ROUTE`; falls back to polling when not enabled;
- `full`: All of the above.

STUN reflection, local NIC scanning, consensus voting, and configuration types are always available.
