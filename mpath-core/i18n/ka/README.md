# მრავალმარშრუტიანი საიმედო გადაცემის პროტოკოლი

`MpSession` არის I/O-გარეშე მრავალმარშრუტიანი საიმედო გადაცემის მდგომარეობის ავტომატი: მომხმარებელი მიღებულ მონაცემთა გრამასა და `Instant`-ს შეჰყავს, გამოსაგზავმელ გრამებს ამოიღებს. ხელის დაკვდენა, მარშრუტების ცალკეული პაკეტნომრული სივრცეები, მარშრუტებს შორის არჩევითი ხელახლა გაგზავნა, ნაკადების განაწილება და გაჭენის კონტროლი — მთელი ეს პროცესი ავტომატში ხორციელდება.

ერთი და იმავე სესიაში ნაკადის მიხედვით შესაძლებელია `Control` / `Highspeed` / `Smooth` გადაცემის არხის შერჩევა; ყოველ მარშრუტზე ორი გაჭენის კონტროლის არხი ინახება — მაღალსიჩქარისი და მშვიდი. მარშრუტების დამატება, გათავისება, ადგილზე მართვის მიღება და ხელახლა დაკავშირება მრავალქსელური კარტების, როუმინგისა და გაფრთხილების გადაკავშირებისთვის გამოიყენება.

ბირთვი არ ეყრდნობა ასინქრონულ რუნტაიმს. ხაზის ფორმატი იხმარებს [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ს, გაჭენის ალგორითმი — [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)-ს, ასინქრონული მართვის დეტალები კი [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) და [hio](https://atomgit.com/net3/hio) წარმოიჩნდება.

## წარმადობა

${ ./bench/overview.md }

## გამოყენება და ინტერფეისი

```rust
//! დემონსტრაცია: ორი რუნტაიმ-გარეშე `MpSession`-ის ოპონენტის შექმნა მემორიულ loopback რიგზე და მონაცემთა ცვლა მათ შორის.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // ამიღე ამ ციკლში გამოსაგზავმელი მონაცემთა გრამები, პაკეტი-პაკეტით გადაეცე საპირისპრო მხარეს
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

  // სერვერს წინასწარ დაუყენე ლოკალური პორტი, კლიენტს აქტიურად დაუმატე სერვერის მარშრუტი
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // handshaking ციკლი, სანამ ორივე მხარე Active-ში არ შემოვა
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // გახსენი მაღალსიჩქარე ორგანიზებული ნაკადი, ჩაწერე და დაასრულე
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // აქტივირე საპირისპრო მხარის თავიდან შეკრება, ამიღე სრული ბლოკი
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

`new(role, cfg, local_port_li, now)` ქმნის სესიას; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` — უწყებენ კავშირის მდგომარეობას.

მონაცემთა შესვლა: `on_datagram(path_id, &[u8], now)` და ნულოვანი-კოპირების `on_datagram_bytes(path_id, Bytes, now)`, შედეგი — შთანთქმული ბაიტების რაოდენობა. მონაცემთა გასვლა: `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, ან `TxSink`-ის `poll_transmit_into` — მომხმარებლის ბაფერის პოლში ადგილზე ჩაწერისთვის. `next_timer(now)` — მომდევნო აქტივაციის მომენტი.

ნაკადების ინტერფეისი: `open_stream(class, ordered)` ქმნის ნაკადს, `queue_send` / `queue_send_or_return` — ჩაწერა, `finish_stream` — გადაცემის დასრულება, `poll_chunk` — `Chunk { stream, data, fin }`-ის ამოღება, `set_stream_class` — აქტიური ნაკადის არხის ადგილზე შეცვლა.

სესიის დონის სანდო-არა მონაცემთა გრამები: `max_datagram_payload`, `queue_datagram` და `poll_datagram`.

### მარშრუტების მართვა

`add_path` / `add_path_with_caps` / `add_path_with_meta` — მარშრუტის დამატება და მისი ნომრის დაბრუნება. `add_path_with_meta` მისამართთა ოჯახის მიხედვით აარჩევს საწყის MTU-სა და სწავლის ზღვარს: IPv4 — 1340 ბაიტიდან, ზღვარი 1472; IPv6 — 1200 ბაიტიდან, ზღვარი 1452; jumbo frame-ის მიმანიშნებლობით 8972-მდე. `MAY_FRAGMENT`-ის შემთხვევაში ზევითი სწავნა გამოივლის; ფრაგმენტაციის მიღებისას `on_path_emsgsize` ნულოვანი RTT-ით ახვეცხბენს ზედა ზღვარს, შემდეგ ეტაპურად ზევით იწევა. მცირე პაკეტების სტაბილური მიღებისა და დიდი პაკეტების უწყვეტი დაკარგვის შემთხვევაში ბნელი ხვრელი (blackhole) დგინდება — დაბრუნება 1200-ზე და 3, 8, 15, 30 წმ გახანგრძლივებულთა ხელახლა სწავნა.

- `add_path_at` — ახალი სავიწროსით ადგილზე იღებს გათავისებულ სლოს, ინარჩუნებს ხაზის პაკეტნომრულ მდგომარეობას.
- `retire_path` / `retire_stale_path` — მითითებული ან ხანგრძლივად უპასუხოდ მყოფი მარშრუტის გათავისება; `free_path_slot_cnt` — თავისუფალი სლოტების რაოდენობის გადანახვა.
- `rebind_path` — მისამართის ცვლილების შემდეგ საპირისპრო მხარესთან ხელახლა დაკავშირება; `find_rebind_path` — ხელახლა დაკავშირებაზე მზა მარშრუტის ძიება.
- `on_path_lost` — მარშრუტის დაკარგვის აღნიშვნა; `drain_path` — ჩაუფლავად პაკეტების დადრეკების შემდეგ დახურვა.
- `register_peer_addr` / `is_known_peer` — მიღებაზე მზა საპირისპრო მხარის მისამართების შენახვა; `observed_addr` / `announce_observed_addr` — NAT-ით დაკვირვებული მისამართების გადამუშავება.

### ნაკადები, გაჭენა და მონაცემთა გრამები

`StreamClass` ოთხვადება `Control`-ად (სიგნალიზაცია და კატალოგი), `Highspeed`-ად (წინა მხარის მასობრივი გადაცემა) და `Smooth`-ად (კულის მხარე და დაბალი დროებითი დანაშენა); განაწილების თანმიმდევრობა: `Control > Highspeed > Smooth`, `Smooth`-ს ინარჩუნებს გაქვაჩვისგან დაცვის მინიმუმს. `set_congestion_mode(mode, now)` — ყველა სანდო-არა მარშრუტზე `mpath-cc` რეჟიმის გადართვა.

`PathState`: `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` — ტრეფიკის მატარებლობის შემოწმება. `CloseReason`: ჩვეულებრივი დახურვა, დროის გასვლა, დაკავებული, პროტოკოლის შეცდომა, უარყოფა, ვერსიის უდარა, სესიის უდარა და სხვ.

### დაკვირვება

`stats()` — `SessionStats`, შეიცავს: მდგომარეობა, სესიის ნომერი, მარშრუტების რაოდენობა, აქტიური მარშრუტების რაოდენობა, სარგასა და in-flight ბაიტები, მიწოდების სიჩქარე და pacing სიჩქარე, მინიმალური `srtt`, მაქსიმალური რიგში დაგვირაბი, ყველაზე ცუდი დაკარგვის მაჩვენებელი, ხელახლა გაგზავნილი პაკეტების რაოდენობა, მიღების ბაფერი და გაგზავნის რიგი.

`path_stat_into(&mut Vec<PathStat>)` — მარშრუტების ცალ-ცალკე სურათის შევსება; ველები: `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` — საინდივიდუო გადანახვები.

### ხაზის ფორმატი და FEC

`wire` მოდული ისვამს 11 ბაიტიან სათავს, კომბინებად კარაკებს, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` და `PacketKind` ტიპებს — პაკეტების შესრულების ან შემოწმებისთვის სესიის გარეთაც შესაძლებელია.

`fec` მოდული ისვამს `FecEncoder`, `FecDecoder` და `FecParityFrame` — ბლოკური წინმორწმანის გადარჩენა (FEC) სესიის გარეთ; `MpConfig`-ის `fec_group_len` და `fec_parity_cnt` განსაზღვრის სესიის ნადაცვალ პროპორციას.

### კონფიგურაცია

| ველი                               | ნაგულისხმები მნიშვნელობა | მნიშვნელობა                                  |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472              | საწყისი და ზედა ზღვარი MTU                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB           | სესიის სარგასი                               |
| `path_max`                         | 32                       | მარშრუტების ზღვარი                           |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16                | ACK დადგეტი და სიხშირის შემცირება            |
| `keepalive` / `idle_timeout`       | 15 s / 60 s              | სიცოცხლის დაცვა და ცალსახად ყოფნის დრო       |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                    | FEC ბლოკისა და კონტროლის პაკეტების რაოდენობა |
| `cc`                               | ნაგულისხმები             | მარშრუტის გაჭენის კონტროლის კონფიგურაცია     |

## წარმადობის ზომვის დეტალები

${ ./bench/detail.md }
