# Oppdaging av offentlege adressar med dobbel stakk og nettverkstopologi

`mpath-pubip` gir asynkron dobbelstakksdetektering av offentlege IPv4-/IPv6-adressar for fleirute-NAT-gjennomtrenging, STUN-atferdsklassifisering frå fleire kjelder, kaldstart av BitTorrent IPv6 Mainline DHT og plattformuavhengig overvaking av attkopling etter sambandsbrot.

Tenesta skil offentlege adressar på fysiske nettverkskort frå virtuelle adressar i overdekningsnettverk og private adressar i lokalt nettverk: Oppdaging av offentlege adressar røystast av tenesteleverandørar med ulike ASN-ar etter kvorumrøysting, slik at éin enkelt node ikkje kan forfalske; overdekningsnettverket identifiserer automatisk Tailscale / WireGuard / ZeroTier og tek bort `docker`, `clash` og `198.18.0.0/15`.

## Bruk og grensesnitt

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Startar teneste i bakgrunnen som overvakar offentlege adressar og endringar i systemnettet
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Ventar til den første dobbelstakksdetekteringa via STUN og BT DHT har oppnådd kvorum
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

Teneste for dobbelstakksdetektering og livsteikn som køyrer i hendingsløkka i `hio`:

- IPv4 og IPv6 blir detekterte parallelt; når éin stakk er utilgjengeleg, blokkerer han ikkje den andre;
- Eit hedge-rase basert på EWMA-RTT og eksponentiell nedkjøling, der røysting skjer gruppert per tenesteleverandør (`ConsensusTally`);
- Integrerer `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` og plattformuavhengig polling som tilbakeslag), og utløyser ei oppdatering etter eit stabiliseringsvindu når nettverkskort eller ruting endrar seg.

### `DhtProber` og kaldstart med speglar

Via [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) vinn ein først opp AAAA-postane for BitTorrent-rotknutane hos DoH-leverandørar som Alibaba og Tencent, og sender BEP 32- / BEP 42-førespurnader med `"want": ["n4", "n6"]`. Ved behov hentar ein dei offisielle Ubuntu-`.torrent`-filane frå speglane til TUNA ved Tsinghua-universitetet og USTC, og kaldstartar eit lokalt DHT-nettverk med låg forseinking via IPv6-tracker og BT `PORT`-meldingar.

### Lesing av ögonblicksbilet og kopiering mellom kjernar

`current` gir trådspesifikk lesing av det nyaste ögonblicksbiletet utan minneallokering.

`replica_channel()` opprettar ein SPSC-kanal; `add_replica_tx(tx)` knyt sendaren til tenesta og sender straks ei kopi av gjeldande ögonblicksbilet. `spawn_replica_listener(rx)` startar ein spegelkopilyttar på ein arbeidskjern og gjer det mogleg å dele offentlege endepunkt utan lås eller atomære variablar.

`trigger_refresh()` ber bakgrunnstenesta om å starte ei detektering med ein gong.

## Funksjonsbrytarar

Tunge avhengigheitsstoff er ikkje aktiverte som standard, slik at `bbb` og kjernemodulen `msync` held seg utan TLS og med lite volum:

- `doh`: RFC 8484 DoH-løysing, som tek inn [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) og TLS-/førespurnadsstakken til `hio`;
- `dht`: Koding og dekoding av BitTorrent Mainline DHT; saman med `doh` gjer det mogleg å detektere direkte på nettet;
- `mirror`: Kaldstart med speglar for IPv6 DHT; inneber `doh` og `dht`;
- `netmon`: Opphavleg overvaking av nettverkshendingar via Linux `AF_NETLINK` / macOS `PF_ROUTE`; ved utilgjesleghet tilbakestiller til polling;
- `full`: Alle ovanfor nemnde.

STUN-refleksjon, skanning av lokale nettverkskort, kvorumrøysting og konfigurasjonstypar er alltid tilgjengelege.
