# Pagtukoy sa Dual-Stack Public IP Address at Network Topology

Ang `mpath-pubip` ay nagbibigay ng asynchronous na dual-stack public IPv4 / IPv6 detection, multi-source STUN behavior classification, BitTorrent IPv6 Mainline DHT cold start, at cross-platform na pagsubaybay sa reconnection para sa multi-path NAT traversal.

Pinaghihiwalay nito ang public IP ng pisikal na network interface, ang virtual address ng overlay network, at ang private IP ng LAN: ang public discovery ay ibinoboto batay sa quorum consensus mula sa mga provider na may iba't ibang ASN, upang maiwasan ang pamemeke ng isang solong node; awtomatikong kinikilala ng overlay network ang Tailscale / WireGuard / ZeroTier, at hinaharang ang `docker`, `clash`, at `198.18.0.0/15`.

## Paggamit at mga Interface

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Simulan ang background service para sa pagsubaybay sa public IP address at mga pagbabago sa network ng system
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Hintayin ang unang dual-stack STUN at BT DHT detection na maabot ang quorum consensus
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

Ang dual-stack detection at keep-alive service na tumatakbo sa `hio` event loop:

- Magkahiwalay na concurrent detection ang IPv4 at IPv6; kapag hindi magagamit ang isang stack, hindi nito hinahadlangan ang kabilang stack;
- Isang hedged racer na batay sa EWMA RTT at exponential backoff, na nagboboto ayon sa grupo ng provider (`ConsensusTally`);
- Pinagsasama ang `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE`, at cross-platform polling fallback), at nagti-trigger ng refresh pagkatapos ng debounce window kapag may pagbabago sa network interface o routing.

### `DhtProber` at Mirror Cold Start

Sa pamamagitan ng [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), inuunang i-query ang AAAA records ng mga BitTorrent root node sa DoH ng Alibaba, Tencent, at iba pa, at ipadala ang BEP 32 / BEP 42 request na may `"want": ["n4", "n6"]`. Kung kinakailangan, kunin ang opisyal na `.torrent` ng Ubuntu mula sa mga mirror ng Tsinghua TUNA at USTC, at gamitin ang IPv6 Tracker at BT `PORT` message para sa cold start ng lokal na low-latency DHT network.

### Pagbasa ng Snapshot at Cross-Core Replication

Ang `current` ay nagbibigay ng thread-local, zero-allocation na pagbasa sa pinakabagong snapshot.

Ang `replica_channel()` ay lumilikha ng isang SPSC channel; ang `add_replica_tx(tx)` ay nagkakabit ng sender sa service at agad na nagpapadala ng isang kopya ng kasalukuyang snapshot. Ang `spawn_replica_listener(rx)` ay naglulunsad ng isang mirror listener sa worker core, na nagbabahagi ng public endpoint nang hindi umaasa sa mutex o atomic variable.

Ang `trigger_refresh()` ay humihiling sa background na magsagawa agad ng isang detection.

## Mga Feature Switch

Sa default, hindi naka-enable ang mga mabibigat na dependency, kaya nananatiling walang TLS footprint ang `bbb` at ang pangunahing `msync`:

- `doh`: RFC 8484 DoH resolution, na nagpapaalis ng TLS/request stack mula sa [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) at `hio`;
- `dht`: BitTorrent Mainline DHT encoding/decoding, na maaaring mag-detect online kapag nakasama ang `doh`;
- `mirror`: IPv6 DHT mirror cold start, na nagpapahiwatig ng `doh` at `dht`;
- `netmon`: Native na network event monitoring sa Linux `AF_NETLINK` / macOS `PF_ROUTE`; kapag hindi naka-enable, babalik sa polling;
- `full`: Lahat ng nabanggit sa itaas.

Ang STUN reflection, pag-scan ng lokal na network card, consensus voting, at mga uri ng configuration ay palaging magagamit.
