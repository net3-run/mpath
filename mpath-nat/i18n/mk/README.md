# Класификација на NAT-понашањата и кодирање/декодирање на STUN

`mpath-nat` е библиотека за утврдување на NAT без влезна/излезна операција: ги систематизира адресите на мапирањето добиени преку STUN-тестирање во 9 типа NAT-понашања и, врз основа на поместувањето на портите, одредува дали симетричниот NAT е предвидлив и дали може директно да се направи пробивање.

Истата crate обезбедува и кодирање/декодирање на STUN-пакетите за врски според RFC 5389, парсирање на пакетите за мапирање порти NAT-PMP и PCP, како и EWMA и пресметување на хеџ-доцнењето за повторна употреба при истовремени тестирања.

## Употреба и интерфејс

```rust
//! Демонстрација на кодирањето/декодирањето на STUN-пакети за врски и класификацијата на NAT-понашањата.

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

  // Кодирајте барање и прочитајте го назад за да ја проверите согласувањето на FINGERPRINT и полињата
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Конструирајте одговор што содржи адреса на мапирање и декодирајте го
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

  // Утврдете го NAT-понашањето врз основа на набљудувањата: мапирањето останува непроменето и не е добиен одговор со промена на IP-адресата/портата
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

Целосниот код е достапен во [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Енум со 9 вредности, усогласен со RFC 5780 и со симетричен NAT со предвидлив чекор:

- `OpenInternet`: локалната јавна IP-адреса е иста со адресата на мапирањето.
- `NoPat`: јавна IP-адреса, но портата е пренапишана во однос 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: конусен NAT со мапирање независно од крајната точка; разликата е во условите за филтрирање на влезните пакети.
- `Symmetric`: портата на мапирањето се менува според целната адреса, а поместувањето не е предвидливо.
- `SymUdpFirewall`: дозволува пакети само кон цели што веќе имаат излезен запис; самото мапирање не се менува според целта.
- `SymmetricEasyInc`, `SymmetricEasyDec`: портата се зголемува или се намалува со фиксен позитивен/отрицателен чекор, па е предвидлива и може да се користи за прскање порти.

Помошни функции за утврдување: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. За серијализација се користат `as_u8` / `from_u8`, а се имплементирани `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` ги прима сите сурови набљудувања од едно тестирање:

- `local_addr`: локалната адреса на врската.
- `mapped_primary`: надворешната адреса пријавена од главната STUN-крајна точка.
- `mapped_other`: мапирањето добиено кога од истата локална сокет-врска се бара втора STUN-крајна точка.
- `mapped_stun_li`: повеќе независни мапирања од STUN, зачувани според редоследот на барањата.
- `recv_change_ip_port`, `recv_change_port`: дали пристигнале одговорите со промена на IP-адресата/портата според RFC 5780.
- `port_sample_li`: мапираните порти добиени од повеќе последователни врски, што се користат за заклучување на чекорот.

`NatClassifier::classify(&input)` враќа `NatReport { nat, mapped, stride }`. `stride` е заклучениот чекор на портата; ако не може да се заклучи, изнесува 0.

### STUN-пакети

`StunReq` претставува Binding Request, а неговите полиња се 12-бајтовскиот `tx_id`, `change_ip`, `change_port` и `add_fingerprint`. `encode_to(&mut buf)` ги запишува податоците во пакетот и ја враќа должината, додека `decode_from(pkt)` го проверува magic cookie и FINGERPRINT. `StunResp` носи две опционални крајни точки, `mapped` и `other`, а интерфејсите за кодирање и декодирање се исти.

### Мапирање порти

- `MapRequest` + `MapProtocol`: `encode_natpmp` генерира NAT-PMP-барање, а `encode_pcp` генерира PCP-барање.
- `decode_natpmp_map` / `decode_pcp_map`: ги парсираат одговорите и ги добиваат `MapLease` или `PcpMapResponse`.
- `renew_after_sec`: го пресметува времето за обновување врз основа на рокот на важење.

### Проценка на доцнењето

`EwmaRtt` ги обединува успешните примероци со `record_ok(rtt_us)` (alpha е 1/4), а со `record_fail(now_ns)` експоненцијално го зголемува задоцнувањето и преминува во период на мирување; `in_cooldown` проверува дали сè уште се во тој период.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` го зема p75 на RTT, го множи со 1,5 и го ограничува во зададениот интервал; тоа служи како хеџ-доцнење за истовремени барања. Кога нема примероци, враќа `fallback`.

### Поврзани crate-и

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): бинарно читање/пишување и `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ги користи резултатите од класификацијата за избор на стратегија за пробивање.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): симулира NAT-гейтвеј со 9 состојби.
