# Divu protokolu publisko adresi un tīkla topoloģijas noteikšana

`mpath-pubip` nodrošina asinhronu divu protokolu publisko IPv4 / IPv6 adresu noteikšanu, vairāku avotu STUN darbības klasifikāciju, BitTorrent IPv6 Mainline DHT auksto sākumsistēmēšanu un starplatformu atvienošanās uzraudzību, lai atbalstītu vairāku maršrutu NAT caurlaides iespējas.

Tas atdala fizisko tīkla saskarnes publiskās adreses, pārklājuma tīkla virtuālās adreses un vietējā tīkla privātās adreses: publisko adreses noteikšanu veic vairāki pakalpojumu sniedzēji ar dažādiem ASN, balsojot pēc balsu vairākuma principa, lai novērstu viena mezgla viltu datu ģenerēšanu; pārklājuma tīkls automātiski atpazīst Tailscale / WireGuard / ZeroTier un izslēdz `docker`, `clash` un `198.18.0.0/15`.

## Lietošana un saskarnes

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Palaiž fona pakalpojumu publisko adresu un sistēmas tīkla izmaiņu uzraudzībai
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Gaida, līdz pirmā divu protokolu STUN un BT DHT noteikšana sasniedz balsu vairākuma konsensu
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

Divu protokolu noteikšanas un aktivitātes uzturēšanas pakalpojums, kas darbojas `hio` notikumu ciklā:

- IPv4 un IPv6 tiek noteikti paralēli; ja viens protokols nav pieejams, tas nebloķē otru;
- uz EWMA RTT un eksponenciālas atdzesēšanas balstīts konkurences paātrinātājs, kas balso pēc pakalpojumu sniedzēju grupām (`ConsensusTally`);
- Integrē `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` un starplatformu aptaujas rezerves variants); pēc tīkla saskarnes vai maršruta izmaiņām atjaunināšanu aktivizē pēc nobīdes loga.

### `DhtProber` un atspoguļojuma aukstā sākumsistēmēšana

Izmantojot [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), vispirms tiek meklēti BitTorrent saknes mezglu AAAA ieraksti, izmantojot Alibaba, Tencent un citu DoH pakalpojumus, un tiek sūtīti BEP 32 / BEP 42 pieprasījumi ar `"want": ["n4", "n6"]`. Nepieciešamības gadījumā tiek lejupielādēti oficiālie Ubuntu `.torrent` faili no Tsinghua TUNA un Ķīnas Zinātņu akadēmijas atspoguļojumiem, izmantojot IPv6 Tracker un BT `PORT` ziņojumus, lai auksti sākumsistēmētu vietējo DHT tīklu ar zemu aizturi.

### Momentuzņēmumu lasīšana un kopēšana starp kodoliem

`current` nodrošina pavedienam lokālu, bez papildu atmiņas piešķiršanas jaunākā momentuzņēmuma lasīšanu.

`replica_channel()` izveido SPSC kanālu; `add_replica_tx(tx)` piesaista nosūtītāju pakalpojumam un nekavējoties nosūta vienu pašreizējā momentuzņēmuma kopiju. `spawn_replica_listener(rx)` darbinieka kodolā palaiž atspoguļojuma klausītāju, ļaujot kopīgot publiskos galapunktus bez savstarpējās bloķēšanas vai atomāriem mainīgajiem.

`trigger_refresh()` pieprasa, lai fona pakalpojums nekavējoties veiktu vienu noteikšanu.

## Iespēju pārslēgšana

Noklusējuma kārtībā smagās atkarības nav iespējotas, tādēļ `bbb` un pamata `msync` saglabā apjomu bez TLS:

- `doh`: RFC 8484 DoH atšifrēšana, ieviešot [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) un `hio` TLS/pieprasījumu kaudzi;
- `dht`: BitTorrent Mainline DHT kodēšana un dekodēšana; kopā ar `doh` iespējama tiešsaistes noteikšana;
- `mirror`: IPv6 DHT atspoguļojuma aukstā sākumsistēmēšana, kas ietver `doh` un `dht`;
- `netmon`: Linux `AF_NETLINK` / macOS `PF_ROUTE` natīvie tīkla notikumu uzraugi; ja nav iespējoti, tiek izmantota aptauja;
- `full`: visi iepriekš minētie.

STUN atstarošana, vietējo tīkla karšu skenēšana, konsensa balsošana un konfigurācijas veidi vienmēr ir pieejami.
