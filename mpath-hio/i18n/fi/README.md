# hio-pohjainen monipolku-siirron sovelmantaso

`mpath-hio` yhdistää sans-I/O-pohjaisen [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) -istunnon [hio](https://atomgit.com/net3/hio) -ajonaikaan.

Yksi reaktoriajoneuvo hallitsee istunnon tilan, useita lähetys- ja vastaanottoajoneuvoja ohjaavat alaväyliä, ja eri-juoksun kutsujat viestivät reaktoriaa rajattuja osahakkuja kautta. Tämä krate hoitaa vain sovelluksen: nollakopio-sivupooli, UDP/TCP-alaväylät, yhteisen portin multiplexointi ja aukotusisäntä, ja ei toista hion ajonaikaa eikä ajoitusta.

## Suorituskykyvertailu

${ ./bench/overview.md }

## Käyttö ja liittymät

```rust
//! Esimerkki: luodaan hion ajonaikaympäristössä kaksiväyläinen UDP-monipolku-istunto ja siirretään yksi virta.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Palvelin sitoo kaksi UDP-väylää porttiin 0; portti varataan vasta accept-kutsun jälkeen
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Asiakas sitoo kaksi väylää samaan osoitteeseen ja luo symmetriset kaksi polkua palvelimen todelliseen osoitteeseen
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Avataan järjestetty nopeatempoinen virta, lähetetään ja suljetaan kirjoitussuunta heti FIN-kommendolla
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("Vastaanotettu {} tavua", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Koko koodi löytyy osoitteesta [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` ja `LocalSlabPool`

`SlabPage` on juoksun paikallisesta areenasta tuleva uudelleenkäytettävä sivu, jonka `SLAB_CAP` on 2 KiB. Se toteuttaa `mpath_link::OwnedBuf`-rajapinnan ja käyttää otsakkeen kurssia varausavaruuden tallennukseen:

- `clear` / `copy_from` / `try_copy_from`: kirjoittaa sisältö uudelleen samaan muistiin.
- `reserve_head` / `advance` / `unadvance`: lisää tai poistaa otsakeen väylässä paikallaan ilman kuorman siirtämistä.
- `prepare_for_rx` / `prepare_len`: järjestää pituuden ja kirjoitettavan väliltä vastaanotusta ennen.

`LocalSlabPool::new(prealloc)` esivarallitsee areenan, `take` ottaa oletussivun, `take_for(cap)` ottaa pienimmän sivun, johon `cap` mahtuu, `SlabPage` palautetaan välittömästi takaisin altaaseen `Drop`:n yhteydessä ja `trim_idle_rss` palauttaa fyysiset sivut järjestelmälle joutilaana ollessa.

### UDP- ja TCP-alaväylät

`HioUdpLink` kääsee hieutetun UDP-pistorasian ja toteuttaa `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: yksittäinen pistorasia tai peräkkäinen porttipooli.
- `bind_reuse_port`: sallii useiden ydinajoneuvojen jakaa saman portin, ja ydinjakaa virtauksen mukaan.
- Rakenteessa tarkistaa GSO:n ja Linuxin `UDP_GRO`:n; `with_mtu` ohittaa ilmoitetun polun MTU:n.
- `set_ttl` asettaa IPv4-TTL:n tai IPv6-hypyn, ja `set_ecn` kytkee lähetys ECN-merkinnän päälle tai pois.

`TcpLink` tarjoaa luotettavan virran, joka jakaa datan `[u16_be-pituus | hyötykuorma]`-kehyksiin. Se ilmoittaa ominaisuuden `LinkCaps::RELIABLE_STREAM` ja tukee kehyksien lähetystä sekä vastaanottamista kahden tavun varatun otsikon ja nollakopiointia hyödyntävän `BytesMut`-puskurin avulla (lisäksi tarjolla on `recv_frame_bytes_mut`, jolla voidaan suoraan irrottaa hallittu `BytesMut`-kehys). `connect` muodostaa yhteyden, kun taas `connect_reuse` ja `sim_open_reuse` tukevat samanaikaista TCP-yhteyden avaamista. `TcpListener::bind` ja `accept` vastaanottavat yhteydet. `TcpError` ja `TcpResult` kokoavat virheet yhteen.

### `HioMpConn` ja `HioMpListener`

`HioMpConn` on yksittäisen istunnon yhteyskäsipinta, ja alakerroksen reaktori jatkaa ajamista sulkemiseen asti:

- `connect(link_li, peer_addr_li, cfg)`: asiakas soittaa, ja polut luodaan parittain muodossa `(link, peer_addr)`.
- `listen(link_li, cfg)`: palvelin luo istunnon jo sitouteeseen linkkiin.
- `from_punched(role, path_li, cfg)`: käyttää suoraan aukotuksella saatua `PunchedPath`-polkua, säilyttäen paikallisen ja etäpäätyn yksi-yhteis.
- `handle()`: hakee ydinajoneuvon `&MpShardHandle`.
- `local_addr_li()`: alaväylän sitoutettu osoite.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: lisää polut käynnissä olevaan istuntoon kuumina.
- `path_delivered_li()` / `path_rx_byte_li()`: kumulatiiviset vahvistetut / RX-tavut polkua kohden.
- `telemetry()`: ei-pidättävä telemetrian lukukäsipinta.
- `into_handle()`: käyttää käsipinnan ja siirtää `MpShardHandle`:n eri-juoksun siirtoon.

`HioMpListener::plan(addr, port_cnt, cfg)`: kirjaa vain sitoutussuunnitelman; `accept`-hetkellä sitoo portit hion ajonaikassa ja palauttaa palvelimen `HioMpConn<HioUdpLink>`:n; `plan_addr_li` voi uudelleenkäyttää määrättyä osoitetta.

### Jaettu istuntokäsipinta `MpSessionHandle`

Sekä `HioMpConn` että `MuxSessionHandle` uudelleenkäyttävät `MpSessionHandle`-käsipintaa `Deref`:n kautta; virta-, datagrammi-, käsiristikko- ja tilastomenetelmät toteutetaan vain kerran:

- `open_stream` / `send` / `recv`: luotettava virta.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: epäluotettava datagrammi.
- `close`: hienovarainen sulkeminen.
- `wait_established` / `is_established`: odottaa tai kysy käsiristikon valmiutta.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: tilastot ja polun hetkitystä.
- `handle()`: hakee `MpShardHandle`.

### `MpShardHandle`

Rajatut käsipinnat ydinajoneuvojen ja reaktoriajoneuvon välillä, joissa tuetaan `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagrammilähetyksiä ja `close`. Estää `Rc<RefCell<_>>`-istunto-tilan viedyn reaktoriajoneuvosta ulos.

### `HioMpMux` ja `MuxSessionHandle`

`HioMpMux` uudelleenkäyttää jaetun UDP-portin ja TCP-kuunteluportin sekaannetun istunto-ID:n mukaisesti:

- `new(udp_li, tcp_listener_li)`: käynnistää yksijuoksun multiplexerin.
- `register(key, cfg)`: rekisteröi istunnon `ObfsKey`:llä ja palauttaa `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: kiinnitä hajoava tai varaväylä olemassa olevaan istuntoon.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: hallinnan kyselyt.
- `send_punch`: lähettää sekaannetun aukotuskuittauksen jaetusta UDP-pistorasiasta.
- `dial_mux_tcp`: soittaa vastapään jaettuun TCP-kuunteluporiin ja suorittaa todennuksen.

`MuxSessionHandle` on `HioMpMux`:iin rekisteröity yksittäisen istunnon käsipinta:

- `session_id()`: rekisteröidyn istunnon numero.
- `path_cnt()`: multiplexerin kautta rekisteröityjen polkujen nykyinen määrä.
- Muut virta-, datagrammi-, käsiristikko- ja tilastomenetelmät uudelleenkäyttävät `MpSessionHandle`-käsipintaa `Deref`:n kautta.

`mux_driver_cfg`, `mux_runtime_builder` ja `tcp_rx_cap` tarjoavat suositellut palvelimen asetukset.

### Aukotusisäntä

`HioPunchHost` toteuttaa [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) `PunchHost`-rajapinnan ja tarjoaa UDP-sitoutukset, porttipoolit, TCP:n samanaikaisen avauksen, unen ja kellon, jolloin aukotusstrategiat voivat toimia suoraan todellisissa pistorasioissa.

`ObfsPunchHost::new(key, dir_client)` kääsee sen ympärille [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) -sekaannustason, jolloin kaikki aukotusstrategiat toimivat läpinäkyvästi sekaannetuilla väylillä; `new_aead256` käyttää suuntamuotoista AES-256-GCM-avainta.

### Liittyvät krateet

- [hio](https://atomgit.com/net3/hio): alakerroksen täydentävä asynkroninen ajonaika ja pistorasiat.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): monipolku-protokollan tilakone.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): linkin abstraktio ja puskuris trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): sekaannus ja AEAD-kääsely.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): aukotusstrategiat ja coordinaatio.

## Suorituskykytestin tiedot

${ ./bench/detail.md }
