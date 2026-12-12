# Deterministinen verkko- ja NAT-simulaattori

`mpath-sim` suorittaa monipolkuista protokollaa pelkässä muistissa: virtuaalikello etenee diskreettejä tapahtumia, yhdeksän tilan NAT-porttiasema päättää kartoitukset ja suodatuksen, ja linkit aiheuttavat konfiguraation mukaisesti viiveitä, pakettihävikkiä ja kaistanleveyden rajoituksia. Sama koodi pystyy suorittamaan minuutin mittaisia WAN-scenarioita millisekunneissa, ja tulokset ovat toistettavia.

Se ei sido todellisia verkkokortteja eikä riipu asynkronisesta ajonaalista, vaan `SimWorld` paljastaa solmut, soketit, linkit ja lävistyshostit suoraan yksikkötestien ja regressiotestausten ohjaamiksi.

## Käyttö ja rajapinnat

```rust
//! Esimerkki, joka näyttää, kuinka deterministisessä virtuaaliverkossa suoritetaan kättely ja lähetetään virta.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Kiinteä siemen tekee pakettihävikin, värinän ja ajoituksen täysin toistettavaksi
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Sidotaan virtuaalinen soketti ja haetaan palvelimen julkinen osoite
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Edistetään virtuaaliaikaa 2 ms kerrallaan, kunnes molemmat osapuolet ovat suorittaneet käsityksen
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Lähetetään virta ja luetaan se vastaanottopäässä, lopuksi lopetetaan FIN:llä
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Virtuaaliaika {:?}, vastaanotettu {} tavua", world.elapsed(), got.len());
  Ok(())
}
```

Koko koodi löytyy osoitteesta [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` luo kloonaamisen mahdollistavan maailman käsittelyn; sama siemen ja operaatioiden järjestys tuottavat saman tuloksen.

- `add_node` / `add_node_with_nat`: lisää solmun ja sen NAT-käyttäytymisen sekä palauttaa solmun ID:n.
- `bind_socket` / `bind_socket_with_mtu`: sitoo solmuun virtuaalisen UDP- tai TCP-soketin.
- `node_pub_addr`: hakee solmun NAT-kartoituksen jälkeisen julkisen osoitteen.
- `set_node_profile` / `set_socket_profile`: korvaa linkin parametrit.
- `set_blackout` / `set_socket_blackout`: simuloi linkin katkeamisen.
- `rebind_nat`: vaihtaa solmun julkisen IP-osoitteen ja kattaa roaming-scenariot.
- `node_stat`: lukee kertyneet lähetys- ja vastaanottomäärät, pakettihävikin ja ECN-tilastot.
- `now` / `elapsed` / `advance_by` / `step`: edistää virtuaaliaikaa.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: paketin kaappaus ja pakkeittain etenevä otsikon kulku.

### `LinkProfile`

Kuvaa yksisuuntaisen linkin fyysiset ja operaattorikohtaiset ominaisuudet; oletusarvot vastaavat 20 ms:n puhdasta linkkiä:

- `prop_delay`, `jitter`: etenemisviive ja tasainen värinä.
- `bw_bps`, `queue_byte_cap`: DropTail-pullonkaulan kaistanleveys ja jonon enimmäiskoko.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: yhden tai kahden nopeuden merkkikori, joka voi pudottaa paketteja tai merkitä ECN:llä.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: riippumaton pakettihävikki sekä Gilbert-Elliott-menetelmällä toteutettu ryhmittäinen pakettihävikki.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: pakettien järjestyksen muuttuminen sekä raskaan hännän viivepiikit.
- `ack_compress_span`: yhdistää pieniä ACK-vastauksia.
- `blackout`, `block_udp`, `mtu`: linkin katkaisu, ainoastaan UDP:n estäminen sekä polun MTU-musta aukko.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel-aktiivinen jononhallinta.
- `tcp_rto`: luotettavan TCP-kantaman segmenttien menetyksen jälkeinen uudelleenlähetyksen odotusaika.

`SimLinkStat` kokoaa kummankin suunnan lähetetyt ja vastaanotetut tavut ja paketit sekä satunnaisen, jonon, merkkikorin, NAT:n, MTU:n, CoDelin ja mustan aukon aiheuttamat pakettihävikin syyt, ECN-merkinnät ja TCP:n uudelleenlähetysten määrät.

### `SimNat`

`SimNat` on `NatType`-perusteella reititettävä todellinen tilaporttiasema: kartiomaiselle NAT:lle se ylläpitää päätepisteistä riippumattomia kartoituksia, symmetriselle NAT:lle se allokoi portteja kohdetuplan perusteella ja toteuttaa päätepisteistä riippumattoman, osoitteesta riippuvan sekä portista riippuvan sisään tulevan suodatuksen. `with_port_range` voi kaventaa tai laajentaa kartoitettavien porttien alueen symmetrisen käyttäytymisen simulointia varten.

### Istuntojen ohjaus

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: edistää istuntoparin lähetystä, vastaanottoa ja aikastimia.
- `drive_flow_li(world, flow_li, step)`: edistää samanaikaisesti useita `SimFlow`-ryhmiä, jotka jakavat saman pullonkaulan solmun.
- `run_pair(world, future_a, future_b, max_sim_dur)`: pyytää kahden futuren tuloksia rinnakkain virtuaaliajan kuluessa; soveltuu esimerkiksi lävistyksen kaltaisiin asynkronisiin prosesseihin.

### Lävistys ja välitys

`world.host(node_id)` palauttaa `SimPunchHost`-olennon, joka toteuttaa `mpath_punch::PunchHost`-rajapinnan ja mahdollistaa todellisten lävistystrategioiden käytön simuloiduissa solmuissa. `SimControlPair::new(world, ep_a, ep_b, one_way)` luo parin etenemisviiveellä varustettuja ohjauskanavia, jotka toteuttavat sekä `ControlChannel`- että `PunchSignal`-rajapinnat.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` lisää mihin tahansa linkkiin 4 tavun `ChannelData`-otsikon ja multipleksoi välitysliikennettä kanavien mukaan; `RelayQueue::push_drop_oldest` ja `PushOutcome` tarjoavat rajoitetun jonon ja pudotusstrategian, ja `ChannelDataHdr` vastaa otsikon koodauksesta ja dekoodauksesta.

### Paketin kaappaus ja kulun jäljitys

`PcapWriter` voi kirjoittaa libpcap-muotoon, mikä helpottaa tarkastelua Wiresharkilla; `SimPacketTrace` tallentaa jokaisen lähetetyn viestin solmun, paketin tyypin, järjestysnumeron ja pituuden, jotta voidaan tarkistaa lisäkustannukset ja FEC-suhteet.

### Liittyvät crate:t

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Testattava sans-I/O-sessio.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Linkki- ja puskuriabstraktiot.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT-tyyppimääritelmät.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Rei'itysstrategian suorittaminen simuloitulla isännällä.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Saman istunnon toteutus todellisessa suoritusympäristössä.
