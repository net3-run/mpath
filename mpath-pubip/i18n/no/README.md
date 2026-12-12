# Oppdagelse av dobbeltstakets offentlige adresser og nettverkstopologi

`mpath-pubip` tilbyr asynkron deteksjon av offentlige IPv4- og IPv6-adresser med dobbel stabel for NAT-gjennomtrenging med flere ruter, klassifisering av STUN-atferd fra flere kilder, kaldstart av BitTorrent IPv6 Mainline DHT og plattformuavhengig overvåking av gjenoppretting etter brudd.

Den skiller mellom offentlige adresser på fysiske nettverkskort, virtuelle adresser i overdekningsnettverk og private adresser i lokalnett: Oppdagelse av offentlige adresser avgjøres ved flertallskonsensus fra tjenesteleverandører med ulike ASN-er, slik at én enkelt node ikke kan forfalske resultatet; overdekningsnettverket identifiserer automatisk Tailscale / WireGuard / ZeroTier og utelukker `docker`, `clash` og `198.18.0.0/15`.

## Bruk og grensesnitt

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Starter en bakgrunnstjeneste for overvåking av offentlige adresser og endringer i systemnettverket
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Venter til den første dobbeltstakets STUN- og BT DHT-deteksjon når flertallskonsensus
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

Tjenesten for deteksjon med dobbel stabel og levedyktighetskontroll som kjøres i `hio`-hendelsessløyfen:

- IPv4 og IPv6 detekteres hver for seg parallelt; én stabel blokkerer ikke den andre når den er utilgjengelig;
- En hedge-racer basert på EWMA-RTT og eksponentiell nedkjøling, med gruppering og votering per tjenesteleverandør (`ConsensusTally`);
- Integrasjon med `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` og plattformuavhengig polling som fallback); når nettverkskortet eller rutene endres, utløses en oppdatering etter en stabiliseringsperiode.

### `DhtProber` og kaldstart fra speil

Via [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) forespørres først AAAA-postene for BitTorrent-rotknutene hos DoH-tjenester som Alibaba og Tencent, og det sendes BEP 32-/BEP 42-forespørsler med `"want": ["n4", "n6"]`. Ved behov hentes offisielle Ubuntu-.torrent-filer fra speilserverne til Tsinghua TUNA og USTC, og det lokale lavforsinkelses DHT-nettverket kaldstartes via IPv6 Tracker og BT `PORT`-meldinger.

### Lesing av øyeblikksbilder og kopiering mellom kjerner

`current` tilbyr trådlokalt lesing av det nyeste øyeblikksbildet uten allokeringskostnader.

`replica_channel()` oppretter en SPSC-kanal; `add_replica_tx(tx)` kobler avsenderen til tjenesten og sender straks en kopi av det gjeldende øyeblikksbildet. `spawn_replica_listener(rx)` starter en speilovervåker på en arbeidskjerne og gjør det mulig å dele offentlige endepunkter uten låser eller atomære variabler.

`trigger_refresh()` ber bakgrunnstjenesten om å starte en deteksjon umiddelbart.

## Funksjonsbrytere

Svære avhengigheter er som standard ikke aktivert, slik at `bbb` og kjernebiblioteket `msync` forblir uten TLS-avhengigheter:

- `doh`: RFC 8484 DoH-gjennomgang, som introduserer [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) og TLS-/forespørselsstakken til `hio`;
- `dht`: Koding og dekoding av BitTorrent Mainline DHT, som sammen med `doh` muliggjør deteksjon over nett;
- `mirror`: Kaldstart av IPv6 DHT fra speilservere, som implisitt inkluderer `doh` og `dht`;
- `netmon`: Native nettverkshendelsesovervåking via Linux `AF_NETLINK` / macOS `PF_ROUTE`; ved deaktivert funksjon brukes polling som fallback;
- `full`: Alle funksjonene ovenfor.

STUN-refleksjon, skanning av lokale nettverkskort, flertallskonsensus og konfigurasjonstyper er alltid tilgjengelige.
