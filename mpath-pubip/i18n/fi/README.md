# Kaksikerroksinen julkinen osoite ja verkon topologian havainnointi

`mpath-pubip` tarjoaa monipolkuiseen NAT-läpäisyyn asynkronisen kaksikerroksisen julkisten IPv4- ja IPv6-osoitteiden havainnoinnin, useista lähteistä saatavien STUN-käyttäytymysten luokittelun, BitTorrent IPv6 Mainline DHT:n kylmäkäynnistyksen sekä alustojen välisen yhteydenkatkoksen jälkeisen uudelleenkytkennän seurannan.

Se erottaa fyysisen verkkoliittymän julkisen osoitteen, peiteverkon virtuaaliosoitteen ja paikallisverkon yksityisen osoitteen toisistaan: julkisten osoitteiden havainnoinnissa useat eri ASN:iden palveluntarjoajat äänestävät määräenemmistöllä, mikä estää yksittäistä solmua väärentämästä tietoja; peiteverkko tunnistaa automaattisesti Tailscale / WireGuard / ZeroTier ja jättää pois `docker`, `clash` sekä `198.18.0.0/15`.

## Käyttö ja rajapinnat

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Käynnistää taustalla julkisten osoitteiden ja järjestelmän verkkomuutosten seurannan
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Odottaa, kunnes ensimmäinen kaksikerroksinen STUN- ja BT DHT -havainnointi saavuttaa määräenemmistön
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

`hio`-tapahtumalohkossa toimiva kaksikerroksinen havainnointi- ja eloonjääntipalvelu:

- IPv4- ja IPv6-havainnointi suoritetaan kummallekin kerrokselle rinnakkain, eikä toisen kerroksen käytettävyyskatkos estä toisen toimintaa;
- EWMA RTT:hen ja eksponentiaaliseen jäähdytysviiveeseen perustuva kilpailun tasapainottaja äänestää palveluntarjoajaryhmittäin (`ConsensusTally`);
- Integroi `PlatformNetMonitor`-komponentin (Linuxin `AF_NETLINK`, macOSin `PF_ROUTE` sekä alustojen välinen kyselypalautus), joka laukaisee päivityksen vaimennusajan jälkeen verkkoliittymän tai reitityksen muuttuessa.

### `DhtProber` ja peiliverkon kylmäkäynnistys

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh)-palvelun kautta kysytään ensin BitTorrentin juurisolmujen AAAA-tietueita esimerkiksi Alibaban ja Tencentin DoH-palveluista sekä lähetetään BEP 32 / BEP 42 -pyyntö, jossa on `"want": ["n4", "n6"]`. Tarvittaessa ladataan Tsinghuan TUNA- ja Kiinan tiedeakatemian peilipalvelimilta Ubuntun viralliset `.torrent`-tiedostot ja käynnistetään paikallinen, vähäviiveinen DHT-verkko kylmäkäynnistyksenä IPv6 Trackerin ja BT:n `PORT`-viestien avulla.

### Kuvankaappauksen lukeminen ja ytimienvälinen kopiointi

`current` tarjoaa säiekohtaisen, nolla-allokointisen pääsyn uusimpaan kuvankaappaukseen.

`replica_channel()` luo SPSC-kanavan; `add_replica_tx(tx)` liittää lähettäjän palveluun ja lähettää välittömästi kopion nykyisestä kuvankaappauksesta. `spawn_replica_listener(rx)` käynnistää työstösäieytimeen peiliseuraajan, jolloin julkisia päätepisteitä voidaan jakaa ilman lukkoja tai atomisia muuttujia.

`trigger_refresh()` pyytää taustaprosessia käynnistämään havainnoinnin välittömästi.

## Ominaisuuskatkaisimet

Raskaat riippuvuudet eivät ole oletusarvoisesti käytössä, joten `bbb` ja ydinmoduuli `msync` säilyvät TLS-vapaina ja pienikokoisina:

- `doh`: RFC 8484 -mukainen DoH-tulkinta, joka tuo mukaan [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) sekä `hio`-kirjaston TLS- ja pyyntöpinon;
- `dht`: BitTorrent Mainline DHT:n koodaus ja purku, joka yhdessä `doh`-ominaisuuden kanssa mahdollistaa online-havainnoinnin;
- `mirror`: IPv6 DHT:n peilikylmäkäynnistys, joka sisältää implisiittisesti `doh`-
- `netmon`: natiivinen verkkotapahtumien kuuntelu Linuxin `AF_NETLINK`- tai macOS:n `PF_ROUTE`-rajapintojen avulla; jos ei ole käytössä, palautuu pollingiin;
- `full`: Kaikki edellä mainitut.

STUN-reflektio, paikallisten verkkokorttien skannaus, konsensusäänestys ja konfiguraatiotyyppi ovat aina käytettävissä.
