# Mitme tee usaldusväärne edastusprotokoll

`MpSession` on I/O-ta mitme tee usaldusväärne edastusolekumasin: kutsuja suunab vastuvõetud andmepaketid ja `Instant` olekumasinasse ning võtab ootele seisvad andmepaketid välja. Kättumine, iga tee sõltumatu paketi numbriruum, teede vaheline valikuline uuesti edastamine, voogude ajastamine ja ummikujuhtimine toimuvad kõik olekumasinas.

Sama sessioon võib voogu kaupa valikuliselt kasutada `Control` / `Highspeed` / `Smooth` saatmiskanali, igal teel on kiire ja sileda ummikujuhtimise kanalid; tee saab lisada, välja seada, kohapeal üle võtta ja uuesti siduda, mitme võrgukaardi, rändamise ja riketevahetuse toetamiseks.

Tuum ei sõltu asünkroonsest ajamist. Kaabelvorming rekasitab [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), ummiku algoritm rekasitab [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asünkroonset ajamist leia [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ja [hio](https://atomgit.com/net3/hio) alt.

## Jõudlus

${ ./bench/overview.md }

## Kasutamine ja liides

```rust
//! Näidis: loob mälus loopback-järjekorral kaks ajamisteta `MpSession` poolt ning vahetab andmeid.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Võta käesoleva vooru ootavad andmepaketid välja ja kanna need pakett kaupa teisele poole
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Server määramis eelnevalt kohaliku porta, klient lisab aktiivselt serveri tee
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Kättumine edasi-tagasi, kuni mõlemad jõuavad olekusse Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Ava kiire järjestatud voog, kirjuta ja lõpeta
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Ajasta teise poole taastamist, võta täielikud blokid välja
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` loob sessiooni; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` päritavad ühenduse olekut.

Andmete sisend on `on_datagram(path_id, &[u8], now)` ja nullkoopia `on_datagram_bytes(path_id, Bytes, now)`, tagastusväärtus on tarbitud baitide arv. Andmete väljund on `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` või `TxSink` kasutamine `poll_transmit_into` kohapealse kirjutusega kutsuja buferipudisse. `next_timer(now)` tagastab järgmise ajastamise hetke.

Vooguliides: `open_stream(class, ordered)` loob voogu, `queue_send` / `queue_send_or_return` kirjutavad, `finish_stream` lõpetab saatmise, `poll_chunk` toob välja `Chunk { stream, data, fin }`, `set_stream_class` lülitab aktiivset voogu kohapeal teise kanali.

Sessioonitasandi usaldamatud andmepaketid haldab `max_datagram_payload`, `queue_datagram` ja `poll_datagram`.

### Teehaldus

`add_path` / `add_path_with_caps` / `add_path_with_meta` lisavad tee ja tagastavad tee numbru. `add_path_with_meta` valib algse MTU ja uurimise ülemise piiri aadressiperemääre järgi: IPv4 algab 1340 baityst, piir 1472; IPv6 algab 1200 baityst, piir 1452; jumbokaader näit kuni 8972. Kui `MAY_FRAGMENT` on seatud, vahelejätta ülespoole uurimine; kui tükeldamata toetus on olemas, kitsendab `on_path_emsgsize` null RTT-l ülemist piiri, seejärel platoo ja varajase peatamise sammuga ülespoole uuritakse. Kui väikesed paketid käivad normaalselt, kuid suured paketid kaovad järjest, tuvastatakse must auk, langetatakse 1200-ni ja uuesti uuritakse 3, 8, 15, 30 sekundi taganeva viivitusega.

- `add_path_at` võtab uue lingiga kohapeal üle väljastatud sloti, säilitades liini paketi numbrid oleku.
- `retire_path` / `retire_stale_path` väljastavad määratud või pikka aega ilma vastuseta tee, `free_path_slot_cnt` pärib taastatavaid sloote.
- `rebind_path` sidub teise poolt uuesti aadressi muutumise järel, `find_rebind_path` otsib uuesti sidutavaid teesid.
- `on_path_lost` märgib tee kaotuse, `drain_path` sulgeb transiidipakettide tühjendamise järel.
- `register_peer_addr` / `is_known_peer` hoitavad aktsepteeritavaid vastase aadresse, `observed_addr` / `announce_observed_addr` käsitsevad NAT observeeritud aadresse.

### Voogud, ummik ja andmepaketid

`StreamClass` jaguneb `Control` (signaalimine ja kataloog), `Highspeed` (esiplaani massiedastus) ja `Smooth` (tagaplaan ja madal latentsus); ajastamise järjekord on `Control > Highspeed > Smooth`, `Smooth` säilitab näljavitava miinimumpiiri. `set_congestion_mode(mode, now)` vahetab kõigil usaldamatutel teedel `mpath-cc` režiimi.

`PathState` on `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` tuvastab, kas tee ikka veel liiklust kannab. `CloseReason` eristab normaalset sulgemist, ajaületust, hõivatust, protokolliviga, keeldmist, versioonivastet ja sessioonivastet.

### Jälgimine

`stats()` tagastab `SessionStats`, sisaldab olekut, sessiooninumbrit, teede arvu, aktiivsete teede arvu, akna ja transiidi käigus olevaid baitide, tarnekiirust ja tempojuhtimise kiirust, minimaalset `srtt`, maksimaalset oote aega, halvimat paketikaotuse määra, uuesti edastatud pakettide arvu, vastuvõtupuferit ja saatmisjärjekorda.

`path_stat_into(&mut Vec<PathStat>)` täidab tee kaupa hetkepildid, väljad hõlmavad `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` pakuvad üksikväärtuste pärimist.

### Kaabelvorming ja FEC

`wire` moodul eksportib 11-baidise pakupea, koondatavad raamid, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ja `PacketKind` tüübid; paketeid saab sessioonist ehitada või kontrollida.

`fec` moodul eksportib `FecEncoder`, `FecDecoder` ja `FecParityFrame`, pakkudes sessiooni-st rühma edaspidist veaparandust; `MpConfig` `fec_group_len` ja `fec_parity_cnt` määravad sessiooni vaiki suhet.

### Seadistamine

| Väli                               | Vaikimisi väärtus | Tähendus                            |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472       | Algne ja ülemine MTU                |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB    | Sessiooni aken                      |
| `path_max`                         | 32                | Teede ülemine piir                  |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16         | Kinnituse viivitus ja sagedus       |
| `keepalive` / `idle_timeout`       | 15 s / 60 s       | Elushoidmine ja tühikäigu ajaületus |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0             | FEC rühma ja kontrollpakettide arv  |
| `cc`                               | Vaikimisi         | Tee ummikujuhtimise seadistus       |

## Jõudluse hindamise üksikasjad

${ ./bench/detail.md }
