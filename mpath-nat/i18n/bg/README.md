# Класификация на поведението на NAT и кодиране/декодиране на STUN

`mpath-nat` е библиотека за определяне на NAT без I/O: обобщава адресите на мапирането, получени чрез STUN сондиране, в 9 типа поведение на NAT и въз основа на отместването на портите определя дали симетричният NAT е предвидим и дали може директно да се пробие.

Същият crate предлага също кодиране и декодиране на STUN пакети за свързване по RFC 5389, анализиране на пакети за мапиране на портове NAT-PMP и PCP, както и EWMA и изчисляване на хедж закъсненията за повторно използване при едновременни сонди.

## Използване и интерфейс

```rust
//! Демонстрация на кодирането и декодирането на STUN пакети за свързване и класификацията на поведението на NAT.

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

  // Кодиране на заявка и обратно прочитане за проверка на съответствието на FINGERPRINT и полетата
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Конструиране и декодиране на отговор, съдържащ адрес на мапиране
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

  // Определяне на поведението на NAT въз основа на наблюденията: мапирането остава непроменено и не е получен отговор с промяна на IP адреса или порта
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

Пълният код е в [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Перечисление с 9 стойности, съответстващо на RFC 5780 и на симетричен NAT с предвидим стъпков прираст:

- `OpenInternet`: местният публичен IP адрес съвпада с адреса на мапирането.
- `NoPat`: публичен IP адрес, но портът е променен по начин 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: конусен NAT с мапиране, независимо от крайната точка; различията са в условията за филтриране на входящи пакети.
- `Symmetric`: портът на мапирането се променя според целевия адрес, а отместването не е предвидимо.
- `SymUdpFirewall`: пропуска само пакети към целеви адреси, за които вече има запис на изходящ трафик; самото мапиране не се променя според целта.
- `SymmetricEasyInc`, `SymmetricEasyDec`: портът се увеличава с фиксиран положителен или отрицателен стъпък, което позволява предвиждане и използване за разпръскване на портове.

Помощни функции за определяне: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. За сериализация се използват `as_u8` / `from_u8`, а интерфейсите `Encode` / `Decode` са реализирани.

### `NatClassifier`

`NatProbeInput` приема всички първоначални наблюдения от едно сондиране:

- `local_addr`: местният свързан адрес.
- `mapped_primary`: външният адрес, докладван от основната STUN крайна точка.
- `mapped_other`: мапирането, получено от същия локален сокет при заявка към втора STUN крайна точка.
- `mapped_stun_li`: множество независими STUN мапираня, записани в реда на заявките.
- `recv_change_ip_port`, `recv_change_port`: дали са пристигнали отговорите с промяна на IP адреса или на порта според RFC 5780.
- `port_sample_li`: портовете на мапирането, получени при последователни свързвания, използвани за изчисляване на стъпъка.

`NatClassifier::classify(&input)` връща `NatReport { nat, mapped, stride }`. `stride` е изчисленият стъпък на портовете; ако не може да бъде изчислен, стойността е 0.

### STUN пакети

`StunReq` представлява Binding Request и съдържа 12-байтовия `tx_id`, `change_ip`, `change_port` и `add_fingerprint`. `encode_to(&mut buf)` записва пакета и връща дължината му, а `decode_from(pkt)` проверява magic cookie и FINGERPRINT. `StunResp` съдържа две опционални крайни точки — `mapped` и `other` — и използва същите интерфейси за кодиране и декодиране.

### Мапиране на портове

- `MapRequest` + `MapProtocol`: `encode_natpmp` генерира заявка NAT-PMP, а `encode_pcp` генерира заявка PCP.
- `decode_natpmp_map` / `decode_pcp_map`: разбират отговора и връщат `MapLease` или `PcpMapResponse`.
- `renew_after_sec`: изчислява времето за подновяване въз основа на срока на наема.

### Оценяване на закъснението

`EwmaRtt` използва `record_ok(rtt_us)` за обединяване на успешните проби (alpha е 1/4), `record_fail(now_ns)` за експоненциално отлагане при неуспех и преминаване в режим на охлаждане, а `in_cooldown` проверява дали режимът на охлаждане все още е активен.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` взема p75 на RTT, умножава го по 1,5 и го ограничава в зададения диапазон, като използва резултата като хедж закъснение за едновременни заявки; при липса на проби връща `fallback`.

### Свързани crate-ове

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): бинарно четене и записване и интерфейси `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): използва резултатите от класификацията за избор на стратегия за пробиване.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): симулира NAT шлюз с 9 състояния.
