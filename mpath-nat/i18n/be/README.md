# Класіфікацыя паводзін NAT і кадаванне/дэкадаванне STUN

`mpath-nat` — гэта бібліятэка для вызначэння NAT без I/O: яна арганізоўвае адрасы мапінгу, атрыманыя ў выніку праслежавання STUN, у 9 тыпаў паводзін NAT і на аснове зрушэння портаў вызначае, ці з'яўляецца сіметрычны NAT прадказальным і ці магчыма непасрэднае прабіцця.

Той жа crate таксама забяспечвае кадаванне/дэкадаванне паведамленняў STUN Binding згодна з RFC 5389, разбору паведамленняў аб мапінгу портаў NAT-PMP і PCP, а таксама разлік EWMA і хеджнага затрымкі для паўторнага выкарыстання ў паралельным праслежаванні.

## Выкарыстанне і інтэрфейс

```rust
//! Деманстрацыя кадавання/дэкадавання паведамленняў STUN Binding і класіфікацыі паводзін NAT.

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

  // Закодуюем запыт і прачытаем назад, каб праверыць адпаведнасць FINGERPRINT і палёў
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Створым адказ з адрасам мапінгу і дэкадуем яго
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

  // Па назіраннях вызначаем паводзіны NAT: мапінг не змяніўся і адказ на змену IP/порта не атрыманы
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

Поўны код глядзіце ў [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Пералік з 9 значэннямі, адпаведны RFC 5780 і сіметрычнаму NAT з прадказвальным крокам:

- `OpenInternet`: публічны адрас машыны супадае з адрасам мапінгу.
- `NoPat`: публічны IP, але порт перапісваецца ў суадносінах 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: конусныя NAT з мапінгам, не залежным ад кропкі прызначэння, адрозніваюцца ўмовамі ўстанаўлення ўваходнага фільтра.
- `Symmetric`: порт мапінгу змяняецца ў залежнасці ад адраса прызначэння, зрушэнне непрадказальнае.
- `SymUdpFirewall`: прапушчае толькі тыя кропкі прызначэння, для якіх існуе запіс выхаднога злучэння, сам мапінг не змяняецца ў залежнасці ад прызначэння.
- `SymmetricEasyInc`, `SymmetricEasyDec`: порты зрушваюцца з пастаянным станоўчым/адмоўным крокам, прадказальнае і выкарыстоўваецца для сканіравання портаў.

Дапаможныя метады вызначэння: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Сярыялізацыя праз `as_u8` / `from_u8`, рэалізавана `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` прымае ўсе сырыя назіранні аднаго праслежавання:

- `local_addr`: лакальны адрас привязкі.
- `mapped_primary`: знешні адрас, паведаджаны асноўным STUN-краем.
- `mapped_other`: мапінг, атрыманы ад другога STUN-краю праз той жа лакальны сокет.
- `mapped_stun_li`: некалькі незалежных STUN-мапінгаў, запісаных у парадку запросаў.
- `recv_change_ip_port`, `recv_change_port`: ці прыйшоў адказ на змену IP/порта згодна з RFC 5780.
- `port_sample_li`: порты мапінгу, атрыманыя пры некалькіх паслядоўных привязках, для вызначэння кроку.

`NatClassifier::classify(&input)` вяртае `NatReport { nat, mapped, stride }`. `stride` — вызначаны крок портаў, роўны 0, калі яго нельга вызначыць.

### Паведамлення STUN

`StunReq` — гэта Binding Request, палі: 12-байтавы `tx_id`, `change_ip`, `change_port` і `add_fingerprint`. `encode_to(&mut buf)` запісвае паведамленне і вяртае даўжыню, `decode_from(pkt)` праверяе magic cookie і FINGERPRINT. `StunResp` змяшчае `mapped` і `other` — два факультатыўныя краі; інтэрфейс кадавання/дэкадавання тое жа.

### Мапінг портаў

- `MapRequest` + `MapProtocol`: `encode_natpmp` стварае запыт NAT-PMP, `encode_pcp` стварае запыт PCP.
- `decode_natpmp_map` / `decode_pcp_map`: разбор адказу, атрымліваецца `MapLease` або `PcpMapResponse`.
- `renew_after_sec`: вызначае час абнаўлення па тэрміне арэнды.

### Ацэнка затрымкі

`EwmaRtt`: `record_ok(rtt_us)` скручвае паспяховыя выбаркі (альфа = 1/4), `record_fail(now_ns)` экспаненцыяльнае адступленне перавадзіць у астыванне, `in_cooldown` праверка, ці ўсё яшчэ ў астыванні.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` бярэ p75 RTT і памнажае на 1.5, абмежаванне ў зададзеным інтэрвале, выкарыстоўваецца як хеджная затрымка для паралельных запытаў; без выбарак вяртае `fallback`.

### Звязаныя crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): чытанне/запіс двайковага каду і `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): выкарыстанне вынікаў класіфікацыі для выбару стратэгіі прабіцця.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): мадэль 9-становага NAT-шлюзу.
