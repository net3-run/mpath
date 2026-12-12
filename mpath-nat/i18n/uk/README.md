# Класифікація поведінки NAT та кодування/декодування STUN

`mpath-nat` — бібліотека для визначення NAT без вводу-виводу: узагальнює адреси проєкцій, отримані під час зондування STUN, у 9 типів поведінки NAT, а за зміщенням портів визначає, чи є симетричний NAT передбачуваним і чи можна безпосередньо пробивати крізь нього тунель.

Той самий crate також надає кодування/декодування пакетів прив'язки STUN за RFC 5389, розбір пакетів проєкції портів NAT-PMP і PCP, а також EWMA й розрахунок компенсуючої затримки для спільного використання під час паралельного зондування.

## Використання та інтерфейс

```rust
//! Демонстрація кодування/декодування пакетів прив'язки STUN і класифікації поведінки NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // Кодуємо запит і читаємо відповідь, перевіряючи відповідність FINGERPRINT та полів
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Створюємо відповідь із адресою проєкції та декодуємо її
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // За спостереженнями визначаємо поведінку NAT: проєкція не змінилася й не надійшло відповіді зі зміною IP/порта
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

Повний код див. у [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Перелік із 9 значень, узгоджений із RFC 5780 і симетричними NAT із передбачуваним кроком:

- `OpenInternet`: локальна публічна адреса збігається з адресою проєкції.
- `NoPat`: публічна IP-адреса, але порт замінено за схемою 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: конусні NAT із незалежною від кінцевої точки проєкцією; відмінності полягають у умовах фільтрації вхідних пакетів.
- `Symmetric`: порт проєкції змінюється залежно від цільової адреси, а зміщення непередбачуване.
- `SymUdpFirewall`: пропускає пакети лише до цільових адрес, для яких уже є запис про вихідні пакети; сама проєкція не змінюється залежно від цілі.
- `SymmetricEasyInc`, `SymmetricEasyDec`: порт збільшується або зменшується на фіксований крок, тому його можна передбачити й використовувати для розпилення портів.

Допоміжні методи визначення: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Для серіалізації використовуються `as_u8` / `from_u8`; реалізовано `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` приймає всі первинні спостереження за одним зондуванням:

- `local_addr`: локальна прив'язана адреса.
- `mapped_primary`: зовнішня адреса, про яку повідомляє основна кінцева точка STUN.
- `mapped_other`: проєкція, отримана за допомогою запиту до другої кінцевої точки STUN із того самого локального сокета.
- `mapped_stun_li`: кілька незалежних проєкцій STUN, зафіксованих у порядку запитів.
- `recv_change_ip_port`, `recv_change_port`: чи надійшли відповіді RFC 5780 зі зміною IP або порту.
- `port_sample_li`: порти проєкцій, отримані під час послідовних прив'язань, для виведення кроку.

`NatClassifier::classify(&input)` повертає `NatReport { nat, mapped, stride }`. `stride` — виведений крок порту; якщо його не вдалося визначити, значення дорівнює 0.

### Пакети STUN

`StunReq` позначає Binding Request; його поля — 12-байтовий `tx_id`, `change_ip`, `change_port` і `add_fingerprint`. Метод `encode_to(&mut buf)` записує пакет і повертає його довжину, а `decode_from(pkt)` перевіряє magic cookie та FINGERPRINT. `StunResp` містить дві необов'язкові кінцеві точки — `mapped` і `other`; інтерфейси кодування/декодування ті самі.

### Проєкція портів

- `MapRequest` + `MapProtocol`: `encode_natpmp` генерує запит NAT-PMP, а `encode_pcp` — запит PCP.
- `decode_natpmp_map` / `decode_pcp_map`: розбирають відповідь і отримують `MapLease` або `PcpMapResponse`.
- `renew_after_sec`: обчислює час поновлення на основі строку оренди.

### Оцінювання затримки

`EwmaRtt` за допомогою `record_ok(rtt_us)` згортає успішні вибірки (alpha = 1/4), а `record_fail(now_ns)` експоненціально збільшує паузу й переходить у стан очікування; `in_cooldown` перевіряє, чи триває цей стан.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` бере p75 значень RTT, множиться на 1,5 і обмежує результат заданим діапазоном; це значення використовується як компенсуюча затримка для паралельних запитів. Якщо вибірки відсутні, повертається `fallback`.

### Пов'язані crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): бінарне читання/запис та `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): вибір стратегії пробивання на основі результатів класифікації.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): симуляція шлюзу NAT із 9 станами.
