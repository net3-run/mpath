# Протокол за многу-патен сигуран пренос

`MpSession` е машина за состојба без I/O за многу-патен сигуран пренос: повикувачката страна ги внесува примените датални и `Instant`, а ги извлекува зачуваните датални за испраќање. Претресот, независниот простор за броеви на пакети по патека, селективното повторно испраќање преку патишта, распоредувањето на потоците и контролата на згуснетоста се завршуваат внатре во машината за состојба.

Истата сесија може по поток да избере `Control` / `Highspeed` / `Smooth` канал за испраќање; секоја патека одржува два канали за контрола на згуснетоста – брз и мазен. Патиштата можат да се додадат, повлечат, преземат на лице место и повторно вратат, за повеќе мрежни картички, ромување и преминување при грешки.

Јадрото не зависи од асинхрон извршување. Линискиот формат се користи повторно од [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), алгоритмите за згуснетост се користат повторно од [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), а асинхроното движење се наоѓа во [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) и [hio](https://atomgit.com/net3/hio).

## Перформанси

${ ./bench/overview.md }

## Користење и интерфејси

```rust
//! Пример за поставување на два краја без извршување на `MpSession` преку мемориска петлена редица и размена на податоци.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Издвој ги зачуваните датални за ова коло и прениеси ги пакет по пакет до другиот крај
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

  // Серверот предвидно поставува локален порт; клиентот активно ја додава серверската патека
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Идент-повратен претрес, сè додека двете страни не влезат во Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Отвори брз редоследен поток, запиши и заврши
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Движи го другиот крај за реконструкција; извади целосен блок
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

`new(role, cfg, local_port_li, now)` создава сесија; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` прашуваат за состојбата на врската.

Влезните точки за податоци се `on_datagram(path_id, &[u8], now)` и без-копирањето `on_datagram_bytes(path_id, Bytes, now)`; вратената вредност е бројот на потрошени бајти. Излезните точки за податоци се `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, или користејќи `TxSink` со `poll_transmit_into` за за пишување на повикот во буферот. `next_timer(now)` враќа следниот момент кога треба да се движи.

Интерфејс за потоци: `open_stream(class, ordered)` создава поток, `queue_send` / `queue_send_or_return` пишуваат, `finish_stream` го завршува испраќањето, `poll_chunk` вади `Chunk { stream, data, fin }`, `set_stream_class` може на активен поток да го сменит каналот на лице место.

Несигурни датални на ниво сесија се обработуваат со `max_datagram_payload`, `queue_datagram` и `poll_datagram`.

### Управување со патишта

`add_path` / `add_path_with_caps` / `add_path_with_meta` додаваат патека и враќаат број на патеката. `add_path_with_meta` избира почетна MTU и горна граница за проба според семејството на адреси: IPv4 почнува од 1340 бајта, горна граница 1472; IPv6 почнува од 1200 бајта, горна граница 1452; јамбски рамки може да стигнат до 8972. Кога е присутно `MAY_FRAGMENT`, се прескокнува наоѓањето нагоре; кога се поддржува без фрагментација, `on_path_emsgsize` го сузголва горниот лимит со нула RTT, а потоа врши наоѓање нагоре со платформа и корак за рано задржување. Кога мали пакети работат нормално, а големи пакет последователно се губат, се детектира црна дупка; се враќа на 1200 и се прави повторно откривање со повлечење од 3, 8, 15, 30 секунди.

- `add_path_at` со нова врска го презема повлеченото слото на лице место, задржувајќи ја линиската пакет-број состојба.
- `retire_path` / `retire_stale_path` повлечуваат наведена или долго без одговор патека; `free_path_slot_cnt` прашува за повратливи слотови.
- `rebind_path` повторно ја врзува другиот крај по промена на адреса; `find_rebind_path` бара патишта што можат да се повратат.
- `on_path_lost` ја означува изгубената патека; `drain_path` ја затвора по исцедување на пакети во тек.
- `register_peer_addr` / `is_known_peer` одржуваат прифатливи адреси на другиот крај; `observed_addr` / `announce_observed_addr` обработуваат NAT-набљудувани адреси.

### Потоци, згуснетост и датални

`StreamClass` се дели на `Control` (сигналинг и каталози), `Highspeed` (преден план, масовно) и `Smooth` (заден план и ниска латенца); редоследот на распоредување е `Control > Highspeed > Smooth`, `Smooth` го задржува долнотограничното заштитно ниво против гладување. `set_congestion_mode(mode, now)` за сите несигурни патишта го менува режимот на `mpath-cc`.

`PathState` е `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` утврдува дали сè уште може да носи трафик. `CloseReason` разликува нормално затворање, истечење на времето, зафатеност, грешка во протоколот, одбивање, несеклопај со верзија и несеклопај со сесија.

### Набљудување

`stats()` враќа `SessionStats`, вклучувајќи состојба, број на сесија, број на патишта, број на активни патишта, прозорец и бајти во тек, брзина на испорака и брзина на темпо, минимален `srtt`, максимално закадување во ред, најлош стапка на губење, број на повторно испратени пакети, приемна меморија и испраќачка редица.

`path_stat_into(&mut Vec<PathStat>)` ги полни по-патечки снимки; полјата вклучуваат `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` нудат поединечни прашувања.

### Линиски формат и FEC

Модулот `wire` ги изложува 11-бајтеното заглавие на пакет, составни рамки, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` и `PacketKind` и слични типови; може да се конструираат или проверуваат пакети надвор од сесија.

Модулот `fec` ги изложува `FecEncoder`, `FecDecoder` и `FecParityFrame`, нудејќи FEC со групи надвор од сесијата; `MpConfig` со `fec_group_len` и `fec_parity_cnt` го контролира основниот однос во сесијата.

### Конфигурација

| Полe                               | Основна вредност | Значење                               |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472      | Почетен и горен MTU                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB   | Прозорец на сесијата                  |
| `path_max`                         | 32               | Горна граница на патишта              |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16        | Закадно и ретко потврдување           |
| `keepalive` / `idle_timeout`       | 15 s / 60 s      | Задржување и истечење на мирување     |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0            | FEC група и број на проверочни пакети |
| `cc`                               | Основно          | Конфигурација на згуснетост по патека |

## Детали за оценување перформанси

${ ./bench/detail.md }
