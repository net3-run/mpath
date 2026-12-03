# Protocol de transmissió fiable multipatha

`MpSession` és una màquina d'estats de transmissió fiable multipatha sense I/O: l'invocant hi introdueix els datagrames rebuts i el valor d'`Instant` i n'extreu els datagrames pendents d'enviament. El handshake, l'espai de numeració de paquets independent per camí, la retransmissió selectiva entre camins, la programació de fluxos i el control de congestió es completen tot dins la màquina d'estats.

Una mateixa sessió pot triar per flux el canal d'enviament `Control` / `Highspeed` / `Smooth`; cada camí manté dos canals de control de congestió, d'alta velocitat i de ritme suau. Els camins es poden afegir, retirar, prendre'n possessió in situ i reassignar, per a xarxes multimatriu, itinerància i commutació de fallada.

El nucli no depèn d'un runtime asincrò. El format de cable es reutilitza de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), els algorismes de congestió de [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc); l'impuls asincró es troba a [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) i [hio](https://atomgit.com/net3/hio).

## Rendiment

${ ./bench/overview.md }

## Ús i interfícies

```rust
//! Demostració per establir dos extrems `MpSession` sense runtime sobre una cua de bucle de memòria i intercanviar-hi dades.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Extreu els datagrames pendents d'enviament d'aquest cicle i passa'ls paquet per paquet a l'extrem contrari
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

  // El servidor preestableix el port local; el client afegix activament el camí del servidor
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Handshake de canvi fins que ambdós extrems enteren en Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Obre un flux ordenat d'alta velocitat, hi escriu i el finalitza
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Impulsa la reconstitució a l'extrem contrari; extreu els blocs complets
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

`new(role, cfg, local_port_li, now)` crea la sessió; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps` i `peer_mtu` consulten l'estat de la connexió.

L'entrada de dades és `on_datagram(path_id, &[u8], now)` i la versió sense còpia `on_datagram_bytes(path_id, Bytes, now)`, que retorna el nombre de bytes consumits. La sortida de dades és `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, o bé s'utilitza `poll_transmit_into` de `TxSink` per escriure in situ al pool de memòria de l'invocant. `next_timer(now)` retorna el moment següent en què cal impulsar.

Interfície de fluxos: `open_stream(class, ordered)` crea un flux, `queue_send` / `queue_send_or_return` hi escriu, `finish_stream` finalitza l'enviament, `poll_chunk` extreu `Chunk { stream, data, fin }` i `set_stream_class` permet canviar el canal in situ d'un flux actiu.

Les datagrames no fiables de nivell de sessió es gestionen amb `max_datagram_payload`, `queue_datagram` i `poll_datagram`.

### Gestió de camins

`add_path` / `add_path_with_caps` / `add_path_with_meta` afegeix un camí i n' retorna el número. `add_path_with_meta` selecciona el MTU inicial i el límit de sondeig segons la família d'adreces: IPv4 comença a 1340 bytes amb un límit de 1472; IPv6 comença a 1200 bytes amb un límit de 1452; l'avís de marc gegant pot arribar a 8972. Amb `MAY_FRAGMENT`, s'omet el sondeig cap amunt; quan no es permet la fragmentació, `on_path_emsgsize` estreix el límit superior amb zero RTT i després s'explora cap amunt per pas de platà i pas de parada anticipada. Quan els paquets petits arriben bé però els grans es perden de manera consecutiva, es conclou que hi ha un forat negre: es redueix a 1200 i es torna a sondejar amb retrocés de 3, 8, 15 i 30 segons.

- `add_path_at` pren possessió in situ de l'espai retirat mitjançant un nou enllaç, conservant l'estat de la numeració de paquets del camí.
- `retire_path` / `retire_stale_path` retira un camí especificat o un de llarg sense resposta; `free_path_slot_cnt` consulta els espais disponibles per a recuperació.
- `rebind_path` reassigna l'extrem contrari quan l'adreça canvia; `find_rebind_path` busca camins que es poden reassignar.
- `on_path_lost` marca el camí com a perdut; `drain_path` el tanca un cop s'han esgotat els paquets en trànsit.
- `register_peer_addr` / `is_known_peer` mantenen les adreces d'extrem contrari acceptables; `observed_addr` / `announce_observed_addr` gestionen les adreces observades per NAT.

### Fluxos, congestió i datagrames

`StreamClass` es divideix en `Control` (senyalització i directori), `Highspeed` (lote al primer pla) i `Smooth` (fons i baixa latència); l'ordre de programació és `Control > Highspeed > Smooth`, i `Smooth` reserva un límit inferior per evitar l'estrangulament. `set_congestion_mode(mode, now)` canvia el mode de `mpath-cc` per a tots els camins no fiables.

`PathState` admet els valors `Probe`, `Active`, `Standby`, `Draining` i `Closed`; `is_live` determina si el camí encara pot suportar trànsit. `CloseReason` distingeix entre tancament normal, excediment del temporitzador, ocupat, error de protocol, rebutjament, no concordança de versió i no concordança de sessió, entre d'altres.

### Observabilitat

`stats()` retorna `SessionStats`, que inclou l'estat, el número de sessió, el nombre de camins, el nombre de camins actius, la finestra i els bytes en trànsit, el ritme de lliurament i el ritme de _pacing_, el `srtt` mínim, el retard màxim de cua, la taxa de pèrdua pitjor, el nombre de paquets retransmesos, el búfer de recepció i la cua d'enviament.

`path_stat_into(&mut Vec<PathStat>)` omple un instantani per camí; els camps inclouen `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte` i `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered` i `path_rx_byte` proporcionen consultes individuals.

### Format de cable i FEC

El mòdul `wire` exporta el capçal de paquet de 11 bytes, les frames combinables, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` i `PacketKind`, entre d'altres tipus; permet construir o inspeccionar paquets fora d'una sessió.

El mòdul `fec` exporta `FecEncoder`, `FecDecoder` i `FecParityFrame`, i proporciona correcció de errors en avanç per grups fora de la sessió; `fec_group_len` i `fec_parity_cnt` de `MpConfig` controlen la proporció per defecte dins la sessió.

### Configuració

| Camp                               | Valor per defecte | Significat                                       |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472       | MTU inicial i límit màxim                        |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB    | Finestra de sessió                               |
| `path_max`                         | 32                | Límit de camins                                  |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16         | Confirmacions retardades i de freqüència reduïda |
| `keepalive` / `idle_timeout`       | 15 s / 60 s       | Keepalive i temporitzador d'inactivitat          |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0             | Gruix de FEC i nombre de paquets de paritat      |
| `cc`                               | per defecte       | Configuració de control de congestió del camí    |

## Detall de les proves de rendiment

${ ./bench/detail.md }
