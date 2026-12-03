# Protokol spolehlivého přenosu po více cestách

`MpSession` je stavový automat pro spolehlivý přenos po více cestách bez I/O: volající do něj předává přijaté datagramy a `Instant` a vybírá datagramy určené k odeslání. Handshake, nezávislé prostory čísel paketů pro jednotlivé cesty, selektivní znovupřenosy napříč cestami, plánování toků a řízení zahlcení probíhají uvnitř stavového automatu.

V rámci téže relace lze podle toku volit odesílací kanály `Control` / `Highspeed` / `Smooth`; každá cesta udržuje dva kanály řízení zahlcení, vysokorychlostní a plynulý. Cesty lze přidávat, vyřazovat, přejímat na místě a znovu vázat, což umožňuje využití více síťových karet, roaming a přepnutí při poruše.

Jádro nezávisí na asynchronním běhovém prostředí. Formát na lince využívá [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algoritmy řízení zahlcení využívají [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) a asynchronní ovladače jsou k dispozici v [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) a [hio](https://atomgit.com/net3/hio).

## Výkon

${ ./bench/overview.md }

## Použití a rozhraní

```rust
//! Ukázka vytvoření dvou protějšků `MpSession` bez běhového prostředí na smyčkové frontě v paměti a výměny dat mezi nimi.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Vybrat datagramy čekající na odeslání v tomto kole a předat je protějšku po paketech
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

  // Server přednastaví místní port, klient aktivně přidá cestu k serveru
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Opakovaně provádět handshake, dokud obě strany nepřejdou do stavu Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Otevřít vysokorychlostní uspořádaný tok, zapsat data a ukončit jej
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Řídit opětovné sestavení na protějšku a vybrat kompletní bloky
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

`new(role, cfg, local_port_li, now)` vytváří relaci; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps` a `peer_mtu` slouží k dotazování na stav spojení.

Datovým vstupem jsou `on_datagram(path_id, &[u8], now)` a bezkomílový `on_datagram_bytes(path_id, Bytes, now)`, jejichž návratovou hodnotou je počet spotřebovaných bajtů. Datovým výstupem je `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, případně lze pomocí `poll_transmit_into` s `TxSink` zapisovat přímo do fondu vyrovnávacích pamětí volajícího. `next_timer(now)` vrací nejbližší okamžik, kdy je třeba automat znovu obsloužit.

Rozhraní toků: `open_stream(class, ordered)` vytváří tok, `queue_send` / `queue_send_or_return` zapisují data, `finish_stream` ukončuje odesílání, `poll_chunk` vybírá `Chunk { stream, data, fin }` a `set_stream_class` umožňuje u aktivního toku přepnout kanál za běhu.

Nespolehlivé datagramy na úrovni relace obsluhují `max_datagram_payload`, `queue_datagram` a `poll_datagram`.

### Správa cest

`add_path` / `add_path_with_caps` / `add_path_with_meta` přidávají cestu a vracejí její identifikátor. `add_path_with_meta` volí počáteční MTU a horní mez sondování podle adresní rodiny: IPv4 začíná na 1340 bajtech s horní mezí 1472, IPv6 začíná na 1200 bajtech s horní mezí 1452 a nápověda pro jumbo rámce umožňuje až 8972. Při `MAY_FRAGMENT` se sondování směrem nahoru přeskakuje; pokud je podporován přenos bez fragmentace, `on_path_emsgsize` nejprve s nulovým RTT zúží horní mez a poté se sonduje nahoru po stupních s včasným ukončením. Pokud malé pakety procházejí normálně, ale velké se opakovaně ztrácejí, je cesta označena jako černá díra; po návratu na 1200 se sondování opakuje s prodlevami 3, 8, 15 a 30 sekund.

- `add_path_at` přejímá vyřazený slot novým spojením přímo na místě a zachovává stav číslování paketů na lince.
- `retire_path` / `retire_stale_path` vyřazují zadanou cestu nebo cestu, která dlouho neodpovídá, a `free_path_slot_cnt` zjišťuje počet uvolnitelných slotů.
- `rebind_path` po změně adresy znovu sváže protějšek a `find_rebind_path` vyhledá cestu, kterou lze znovu svázat.
- `on_path_lost` označí cestu jako ztracenou a `drain_path` ji uzavře po vyprázdnění paketů na cestě.
- `register_peer_addr` / `is_known_peer` udržují přijatelné adresy protějšků a `observed_addr` / `announce_observed_addr` zpracovávají adresy pozorované při NAT.

### Toky, zahlcení a datagramy

`StreamClass` se dělí na `Control` (signalizace a adresáře), `Highspeed` (dávkové přenosy v popředí) a `Smooth` (přenosy na pozadí a s nízkou latencí); pořadí plánování je `Control > Highspeed > Smooth` a pro `Smooth` je vyhrazen minimální podíl zabraňující vyhladovění. `set_congestion_mode(mode, now)` přepíná režim `mpath-cc` na všech nespolehlivých cestách.

`PathState` nabývá hodnot `Probe`, `Active`, `Standby`, `Draining` a `Closed`; `is_live` určuje, zda cesta stále může přenášet provoz. `CloseReason` rozlišuje normální uzavření, časový limit, zaneprázdněnost, chybu protokolu, odmítnutí, nesoulad verze, nesoulad relace a další příčiny.

### Pozorování

`stats()` vrací `SessionStats` obsahující stav, identifikátor relace, počet cest, počet aktivních cest, okno a bajty na cestě, rychlost doručování a vysílací tempo (pacing), minimální `srtt`, maximální zpoždění ve frontě, nejhorší míru ztrát, počet znovu odeslaných paketů, přijímací vyrovnávací paměť a odesílací frontu.

`path_stat_into(&mut Vec<PathStat>)` naplňuje snímky jednotlivých cest s poli `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte` a `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered` a `path_rx_byte` poskytují dotazy na jednotlivé hodnoty.

### Formát na lince a FEC

Modul `wire` exportuje 11bajtovou hlavičku paketu, kombinovatelné rámce a typy jako `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` a `PacketKind`, takže umožňuje vytvářet nebo kontrolovat pakety i mimo relaci.

Modul `fec` exportuje `FecEncoder`, `FecDecoder` a `FecParityFrame` a poskytuje skupinovou dopřednou korekci chyb mimo relaci; `fec_group_len` a `fec_parity_cnt` v `MpConfig` řídí výchozí poměry uvnitř relace.

### Konfigurace

| Pole                               | Výchozí hodnota | Význam                                      |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472     | Počáteční a maximální MTU                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB  | Okno relace                                 |
| `path_max`                         | 32              | Maximální počet cest                        |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16       | Zpoždění a snížení frekvence potvrzování    |
| `keepalive` / `idle_timeout`       | 15 s / 60 s     | Udržování spojení a časový limit nečinnosti |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0           | Skupina FEC a počet paritních paketů        |
| `cc`                               | Výchozí         | Konfigurace řízení zahlcení cesty           |

## Podrobné výsledky měření výkonu

${ ./bench/detail.md }
