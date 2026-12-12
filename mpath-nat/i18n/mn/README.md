# NAT-ийн ажиллагааны ангилал болон STUN-ийн кодчлал, тайвчлал

`mpath-nat` нь I/O шаарддаггүй NAT-ийн төрлийг тодорхойлох сан юм: STUN-ийн шинжилгээгээр олсон холбогдох хаягуудыг NAT-ийн 9 төрлийн ажиллагаанд ангилж, боомтын зөрүүг үндэслэн симметрик NAT-ийн хаяг таамаглах боломжтой эсэх, шууд хонгилол хийх боломжтой эсэхийг тодорхойлно.

Мөн энэ crate нь RFC 5389 STUN-ийн холбогдох пакетуудын кодчлал, тайвчлал, NAT-PMP болон PCP-ийн боомт тохируулах пакетуудын задлан, мөн зэрэгцээ шинжилгээнд дахин ашиглах EWMA болон хойшлуулалтын хөмрөлтийн тооцооллыг хангана.

## Ашиглалт ба интерфейс

```rust
//! STUN-ийн холбогдох пакетуудын кодчлал, тайвчлал болон NAT-ийн ажиллагааны ангиллыг үзүүлнэ.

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

  // Өгөгдлийг кодчилж буцаан уншиж, FINGERPRINT болон талбаруудын нийцлийг шалгана
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Холбогдох хаяг агуулсан хариуг бүтээж тайвчилна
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

  // Ажигласан үр дүнгээр NAT-ийн ажиллагааг тодорхойлно: холбогдох хаяг өөрчлөгдөөгүй бөгөөд IP/боомт солигдсон хариу ирээгүй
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

Бүрэн кодыг [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)-аас үзнэ үү.

### `NatType`

RFC 5780 болон таамаглах боломжтой алхмын симметрик NAT-д нийцсэн 9 утгатай тодорхойлолт:

- `OpenInternet`: дотоодын нийтийн хаяг болон холбогдох хаяг ижил.
- `NoPat`: нийтийн IP хаягтай боловч боомтыг 1:1-ээр өөрчилсөн.
- `FullCone`, `Restricted`, `PortRestricted`: холбогдох талын хамааралгүй конусан NAT; ялгаа нь ирэх хөдөлгөөний шүүлтүүрд оршино.
- `Symmetric`: холбогдох боомт зорилтны хаягаас хамааран өөрчлөгдөх бөгөөд зөрүүг нь таамаглах боломжгүй.
- `SymUdpFirewall`: зөвхөн өмнө нь гарсан хөдөлгөөний түүхтэй зорилтны хаягийг зөвшөөрдөг бөгөөд холбогдох хаяг зорилгоосоо хамааран өөрчлөгдөхгүй.
- `SymmetricEasyInc`, `SymmetricEasyDec`: боомт тогтсон эерэг/сөрөг алхмаар нэмэгдэх тул таамаглах боломжтой бөгөөд боомтын цацралтанд ашиглаж болно.

Тодорхойлоход туслах функцүүд: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Сериалчлалд `as_u8` / `from_u8` ашиглан, `Encode` / `Decode`-ийг хэрэгжүүлнэ.

### `NatClassifier`

`NatProbeInput` нь нэг удаагийн шинжилгээний бүх анхдагч ажиглалтыг хүлээн авна:

- `local_addr`: дотоодын холбогдох хаяг.
- `mapped_primary`: гол STUN төгсгөлөөс мэдээлсэн гадаад хаяг.
- `mapped_other`: ижил дотоод socket-оос хоёр дахь STUN төгсгөлд хүсэлт илгээж олсон холбогдох хаяг.
- `mapped_stun_li`: хайлтын дарааллаар тэмдэглэсэн хэд хэдэн бие даасан STUN холбогдох хаяг.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780-ийн IP/боомт солигдсон хариу ирсэн эсэх.
- `port_sample_li`: дараалсан хэд хэдэн холбогдлоор олсон холбогдох боомтууд; алхмыг таамаглахад ашиглана.

`NatClassifier::classify(&input)` нь `NatReport { nat, mapped, stride }` буцаана. `stride` нь таамагдсан боомтын алхам бөгөөд таамаглах боломжгүй бол 0 байна.

### STUN пакетууд

`StunReq` нь Binding Request-ийг илэрхийлэх бөгөөд 12 байт `tx_id`, `change_ip`, `change_port` болон `add_fingerprint` талбаруудтай. `encode_to(&mut buf)` нь пакетад бичиж уртыг буцаана, `decode_from(pkt)` нь magic cookie болон FINGERPRINT-ийг шалгана. `StunResp` нь `mapped` болон `other` гэсэн хоёр сонгох төгсгөлийг агуулдаг бөгөөд кодчлал, тайвчлалын интерфейс нь ижил.

### Боомт тохируулах

- `MapRequest` + `MapProtocol`: `encode_natpmp` нь NAT-PMP хүсэлт, `encode_pcp` нь PCP хүсэлт үүсгэнэ.
- `decode_natpmp_map` / `decode_pcp_map`: хариуг задлан `MapLease` эсвэл `PcpMapResponse`-ийг гаргана.
- `renew_after_sec`: түрээсийн хугацаагаар шинэчлэх хугацааг тооцно.

### Хойшлуулалтын үнэлгээ

`EwmaRtt` нь `record_ok(rtt_us)` ашиглан амжилттай түүврийг нэгтгэнэ (alpha нь 1/4), `record_fail(now_ns)` нь экспоненциал хойшлуулалтаар хөргөлтийн горимд орно, `in_cooldown` нь хөргөлтийн горимд байгаа эсэхийг шалгана.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` нь RTT-ийн p75-ыг 1.5-аар үржүүлж, өгөгдсөн мужид хязгаарлан зэрэгцээ хүсэлтүүдийн хөмрөлтийн хойшлуулалт болгон ашиглана; түүвэр байхгүй бол `fallback` буцаана.

### Холбогдох crate-ууд

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): хоёртын уншилт, бичилт болон `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ангиллын үр дүнг ашиглан хонгилолтын стратегийг сонгоно.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 төлөвтэй NAT хангайг симуляцилана.
