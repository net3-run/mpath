# Zbulimi i adresave publike me dy shtresa dhe i topologjisë së rrjetit

`mpath-pubip` ofron zbulim asinkron me dy shtresa IPv4 / IPv6 për depërtimin NAT me shumë rrugë, klasifikimin e sjelljes së STUN me shumë burime, nisjen në ftohtë të BitTorrent IPv6 Mainline DHT dhe monitorimin e rikontaktimit pas ndërprerjes në shumë platforma.

Ai ndan adresat publike të porteve fizike të rrjetit, adresat virtuale të rrjeteve mbivendëse dhe adresat private të LAN: zbulimi publik kryhet me votim konsensusi sipas kuorumit nga ofrues me ASN të ndryshme, për të shmangur falsifikimin nga një nyje e vetme; rrjeti mbivendës i njeh automatikisht Tailscale / WireGuard / ZeroTier dhe i përjashton `docker`, `clash` dhe `198.18.0.0/15`.

## Përdorimi dhe ndërfaqet

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Nis shërbimin e monitorimit në sfond të adresave publike dhe ndryshimeve të rrjetit të sistemit
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Pret derisa zbulimi i parë me dy shtresa STUN dhe BT DHT të arrijë konsensusin e kuorumit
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

Shërbimi i zbulimit me dy shtresa dhe i ruajtjes së aktivitetit, i cili vrapon në ciklin e ngjarjeve `hio`:

- IPv4 dhe IPv6 zbulohen njëkohësisht; kur njëra shtresë nuk është e disponueshme, ajo nuk e bllokon tjetrën;
- Një garë hedhjeje bazuar në EWMA RTT dhe ftohje eksponenciale, me votim sipas grupeve të ofruesve (`ConsensusTally`);
- Integrim me `PlatformNetMonitor` (`AF_NETLINK` në Linux, `PF_ROUTE` në macOS dhe rënie në kontrollim periodik në platforma të tjera); pas ndryshimit të portës së rrjetit ose rrugëtimit, përditësimi nxitet pas dritares së shmangies së dridhjeve.

### `DhtProber` dhe nisja në ftohtë e pasqyrave

Përmes [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), kërkohen me përparësi rekordet AAAA të nyjeve rrënjë të BitTorrent nga DoH të Alibaba, Tencent e të tjerëve, dhe dërgohen kërkesa BEP 32 / BEP 42 me `"want": ["n4", "n6"]`. Kur është e nevojshme, merren skedarët zyrtarë `.torrent` të Ubuntu-s nga pasqyrat TUNA të Tsinghua-s dhe Universitetit të Shkencës dhe Teknologjisë së Kinës, për të nisur në ftohtë rrjetin DHT vendas me vonesë të ulët përmes Tracker-it IPv6 dhe mesazheve BT `PORT`.

### Leximi i pamjeve të shkurtra dhe kopjimi ndërmjet bërthamave

`current` ofron lexim të pamjes së fundit, lokal për thread dhe pa alokim.

`replica_channel()` krijon një kanal SPSC; `add_replica_tx(tx)` lidh dërguesin me shërbimin dhe shtyn menjëherë një kopje të pamjes aktuale. `spawn_replica_listener(rx)` nis një monitorues pasqyre në bërthamën e punëtorit, duke ndarë pikat përfundimtare publike pa u mbështetur në kyçje reciproke ose ndryshore atomike.

`trigger_refresh()` kërkon që një zbulim të nisë menjëherë në sfond.

## Ndezja-fikja e karakteristikeve

Varësitë e rënda nuk aktivizohen në mënyrë të parazgjedhur, prandaj `bbb` dhe bërthama `msync` ruajnë madhësinë pa TLS:

- `doh`: Zgjidhje DoH sipas RFC 8484, që sjell [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) dhe shtresën TLS/kërkesash të `hio`;
- `dht`: Kodim/dekodim DHT BitTorrent Mainline, i cili, në bashkëpunim me `doh`, mund të kryejë zbulim në linjë;
- `mirror`: Nisje e ftohtë e pasqyrës DHT IPv6, e cila nënkupton `doh` dhe `dht`;
- `netmon`: Monitorim vendor i ngjarjeve të rrjetit nëpërmjet `AF_NETLINK` të Linux / `PF_ROUTE` të macOS; kur nuk aktivizohet, kthehet te kontrolli periodik;
- `full`: Të gjitha më sipër.

Pasqyrimi STUN, skanimi i kartave rrjeti vendase, votimi konsensual dhe llojet e konfigurimit janë gjithmonë në dispozicion.
