# Класификација NAT понашања и кодирање/декодирање STUN-а

`mpath-nat` је библиотека за одређивање NAT-а без I/O операција: прикупља адресе мапирања добијене STUN тестирањем и сврстава их у 9 врста NAT понашања, а на основу помака портова одређује да ли је симетрични NAT предвидљив и да ли је могуће директно отворити рупу кроз NAT.

Исти crate пружа и кодирање/декодирање STUN порука за везе из RFC 5389, анализу порука за мапирање портова NAT-PMP-а и PCP-а, као и EWMA и механизам за компензацију кашњења који се могу поново користити за паралелна тестирања.

## Употреба и интерфејс

```rust
//! Пример кодирања и декодирања STUN поруке за везу и класификације NAT понашања.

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

  // Кодирање захтева и читање одговора ради провере усклађености FINGERPRINT-а и поља
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Конструисање одговора који садржи адресу мапирања и његово декодирање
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

  // Одређивање NAT понашања на основу посматраних резултата: мапирање се не мења и није примљен одговор са променом IP-а или порта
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

Пун код се налази у [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Енумерација са 9 вредности, усклађена са RFC 5780 и симетричним NAT-ом са предвидљивим кораком:

- `OpenInternet`: локална јавна адреса и адреса мапирања су исте.
- `NoPat`: јавни IP, али је порт преписан у односу 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: конусни NAT са мапирањем независним од крајњих тачака, а разлика је у условима филтрирања долазних пакета.
- `Symmetric`: порт мапирања мења се у зависности од одредишне адресе, а помак није предвидљив.
- `SymUdpFirewall`: дозвољава само одредишта која већ имају излазни запис; само мапирање се не мења у зависности од одредишта.
- `SymmetricEasyInc`, `SymmetricEasyDec`: портови се повећавају или смањују фиксним кораком, па су предвидљиви и могу се користити за праљење портова.

Помоћне функције за одређивање: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. За серијализацију служе `as_u8` / `from_u8`, а реализовани су и `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` прима све сирове посматране податке из једног тестирања:

- `local_addr`: локална везана адреса.
- `mapped_primary`: спољна адреса коју пријављује примарна STUN крајња тачка.
- `mapped_other`: мапирање добијено када исти локални сокет затражи другу STUN крајњу тачку.
- `mapped_stun_li`: више независних STUN мапирања забележених редоследом упита.
- `recv_change_ip_port`, `recv_change_port`: да ли су стигли одговори RFC 5780 са променом IP-а односно порта.
- `port_sample_li`: мапирани портови добијени више узастопних веза, који се користе за извођење корака.

`NatClassifier::classify(&input)` враћа `NatReport { nat, mapped, stride }`. `stride` представља изведени корак портова, а ако га није могуће извести, износи 0.

### STUN поруке

`StunReq` представља Binding Request, а његова поља су 12-бајтни `tx_id`, `change_ip`, `change_port` и `add_fingerprint`. `encode_to(&mut buf)` уписује поруку и враћа њену дужину, док `decode_from(pkt)` проверава magic cookie и FINGERPRINT. `StunResp` носи две опционалне крајње тачке, `mapped` и `other`, а интерфејси за кодирање и декодирање су исти.

### Мапирање портова

- `MapRequest` + `MapProtocol`: `encode_natpmp` генерише NAT-PMP захтев, а `encode_pcp` генерише PCP захтев.
- `decode_natpmp_map` / `decode_pcp_map`: анализирају одговор и враћају `MapLease` или `PcpMapResponse`.
- `renew_after_sec`: израчунава време за обнављање на основу периода закупљености.

### Процена кашњења

`EwmaRtt` помоћу `record_ok(rtt_us)` обједињује успешне узорке (алфа је 1/4), док `record_fail(now_ns)` експоненцијално повећава кашњење и улази у период хлађења; `in_cooldown` проверава да ли се систем још увек хлади.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` узима p75 вредност RTT-а, множи је са 1,5 и ограничава у задатом интервалу, користећи резултат као компензационо кашњење за паралелне захтеве; ако нема узорка, враћа `fallback`.

### Повезани crate-ови

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): бинарно читање и писање, као и `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): бира стратегију отварања рупе на основу резултата класификације.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): симулира NAT гејтвеј са 9 стања.
