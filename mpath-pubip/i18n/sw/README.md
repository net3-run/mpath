# Anwani za umma za IPv4/IPv6 na uchunguzi wa topolojia ya mtandao

`mpath-pubip` hutoa uchunguzi wa asinkroni wa IPv4/IPv6 za umma kwa ajili ya kupenya NAT kwa njia nyingi, uainishaji wa tabia za STUN kutoka vyanzo vingi, uzinduzi baridi wa BitTorrent IPv6 Mainline DHT, na usikilizaji wa kuunganisha upya baada ya kukatika kwenye majukwaa mbalimbali.

Hutenganisha anwani za umma za vifaa vya mtandao, anwani za kibunifu za mtandao wa juu, na anwani binafsi za mtandao wa ndani: ugunduzi wa umma hufanywa kwa kura za makubaliano ya idadi ya kutosha kutoka kwa wahudumu wenye ASN tofauti, ili kuzuia nodi moja kubandika data; mtandao wa juu hutambua kiotomatiki Tailscale / WireGuard / ZeroTier, na kuziondoa `docker`, `clash` na `198.18.0.0/15`.

## Matumizi na vizio

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Zindua huduma ya nyuma ya kusikiliza anwani za umma na mabadiliko ya mtandao wa mfumo
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Subiri uchunguzi wa kwanza wa STUN wa IPv4/IPv6 na BT DHT ufikie makubaliano ya idadi ya kutosha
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

Huduma ya uchunguzi na kudumisha uhai ya IPv4/IPv6 inayotekelezwa katika mzunguko wa matukio wa `hio`:

- IPv4 na IPv6 hufanya uchunguzi kwa wakati mmoja; ikiwa mojawapo haiwezi kufanya kazi, haiizuizi nyingine;
- Kwa kutumia mashindano ya kuzuia yanayotegemea EWMA RTT na upunguzaji wa kiwango cha kipeo, hupiga kura kwa kundi la wahudumu (`ConsensusTally`);
- Hujumuisha `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` na mbinu ya kuzunguka kwenye majukwaa mbalimbali), na baada ya mabadiliko ya kifaa au njia ya utangazaji, huanzisha kusasisha baada ya muda wa kuzuia matetemeko.

### `DhtProber` na uzinduzi baridi wa picha

Kwa kutumia [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), hwanza kutafuta rekodi za AAAA za nodi kuu za BitTorrent kupitia DoH za Alibaba, Tencent na wengine, kisha hutuma ombi la BEP 32 / BEP 42 lenye `"want": ["n4", "n6"]`. Ikiwa inahitajika, hupakua faili rasmi za `.torrent` za Ubuntu kutoka kwenye picha za TUNA za Tsinghua na Chuo Kikuu cha Sayansi na Teknolojia cha China, kisha hutumia Tracker ya IPv6 na ujumbe wa `PORT` wa BT kuanzisha mtandao wa DHT wa ndani wenye latensi ya chini.

### Kusoma picha za haraka na kuiga kati ya viini

`current` hutoa ufikiaji wa picha ya hivi karibuni unaofaa kwa kila uti, bila kutenga nafasi mpya.

`replica_channel()` huanzisha njia ya SPSC; `add_replica_tx(tx)` huingiza mtumiaji kwenye huduma na mara moja kutuma nakala ya picha ya sasa. `spawn_replica_listener(rx)` huanzisha msikilizaji wa picha kwenye kiini cha mfanyakazi, na kuruhusu kushiriki ncha za umma bila kutegemea mfululizo wala vigezo vya atomiki.

`trigger_refresh()` hoiomba huduma ya nyuma kuanzisha uchunguzi mara moja.

## Viwango vya kuwasha na kuzima vipengele

Kwa kawaida, viambatisho vikubwa haviwashwi; kwa hiyo `bbb` na `msync` ya msingi hubaki bila TLS:

- `doh`: Uchanganuzi wa DoH wa RFC 8484, unaleta [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) na safu ya TLS/ombi ya `hio`;
- `dht`: Ukodishaji na utenganishaji wa BitTorrent Mainline DHT; pamoja na `doh`, huwezesha uchunguzi mtandaoni;
- `mirror`: Uzinduzi baridi wa picha za IPv6 DHT; hujumuisha `doh` na `dht`;
- `netmon`: Usikilizaji wa asili wa matukio ya mtandao kwa kutumia `AF_NETLINK` ya Linux / `PF_ROUTE` ya macOS; ikiwa haiwashwi, hurejea kwenye kuzunguka kwa kulinganisha;
- `full`: Vipengele vyote vilivyotajwa hapo juu.

Ukaguzi wa STUN, ukaguzi wa kadi za mtandao za ndani, kura za makubaliano na aina za usanidi daima hutatumiwa.
