# Dabeşkirina tevgerên NATê û kodkirin/kodvekirina STUNê

`mpath-nat` pirtûkxaneyeke bê I/O ye ji bo diyarkirina NATê: adresên nexşandî yên bi ceribandina STUNê hatine bidestxistin di 9 cureyên tevgerên NATê de rêk dixe û li gorî dûrahiya portê diyar dike ka NAT-a sîmetrîk pêşbînîbar e an na û gelo dikare rasterast derbasbûn were kirin an na.

Heman crate herwiha kodkirin/kodvekirina peyamên girêdana STUNê yên li gorî RFC 5389, şîrovekirina peyamên nexşandina portê yên NAT-PMP û PCP, û herwiha EWMA û hesabkirina derengiya hedgeyê ji bo ceribandinên hevdem peyda dike.

## Bikaranîn û navgîn

```rust
//! Nimûneya kodkirin/kodvekirina peyama girêdana STUNê û dabeşkirina tevgera NATê.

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

  // daxwazê kod bikin û vegerînin; FINGERPRINT û qadan kontrol bikin
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // bersiva ku adresê nexşandî dihewîne ava bikin û wê kodvekin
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

  // li gorî encamên çavdêriyê tevgera NATê diyar bikin: nexşandin neguheriye û tu bersiva guherandina IP/portê nehatiye wergirtin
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

Koda temam li [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) heye.

### `NatType`

Enumerasyonek bi 9 nirxan, li gorî RFC 5780 û NAT-a sîmetrîk a bi gava pêşbînîbar:

- `OpenInternet`: adresa giştî ya cihî bi adresê nexşandî re yek e.
- `NoPat`: IP-ya giştî heye, lê port bi rêya 1:1 hatiye guhertin.
- `FullCone`、`Restricted`、`PortRestricted`: NAT-ên konî yên bê girêdayîbûna bi cihê din; cudahî di şertên parastina têketinê de ye.
- `Symmetric`: porta nexşandî li gorî adresa armançê diguhere û dûrahiya wê nayê pêşbînîkirin.
- `SymUdpFirewall`: tenê armançên ku berê peyameke derketinê heye derbas dike; xwe nexşandin li gorî armançê naguhere.
- `SymmetricEasyInc`、`SymmetricEasyDec`: port bi gava sabît a erênî/negatîf zêde/dikemîne; pêşbînîbar e û dikare ji bo spreykirina portan were bikaranîn.

Alîkariyên diyarkirinê: `is_open`、`is_cone`、`is_easy_sym`、`is_symmetric`. Ji bo serialîzasyonê `as_u8` / `from_u8` hene û `Encode` / `Decode` pêk tînin.

### `NatClassifier`

`NatProbeInput` hemû çavdêriyên bingehîn ên yek ceribandinê werdigire:

- `local_addr`: adresa girêdana cihî.
- `mapped_primary`: adresa derveyî ya ku cihê sereke yê STUNê ragihandiye.
- `mapped_other`: nexşandina ku ji heman socket-a cihî bi daxwaza cihê duyemîn ê STUNê hatiye wergirtin.
- `mapped_stun_li`: çend nexşandinên serbixwe yên STUNê ku li gorî rêza pirsan hatine tomarkirin.
- `recv_change_ip_port`、`recv_change_port`: gelo peyamên vegerandina guherandina IP/portê yên li gorî RFC 5780 gihîştine an na.
- `port_sample_li`: portên nexşandî yên ji çend girêdanên li pey hev hatine bidestxistin, ji bo texmînkirina gava portê.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` vedigerîne. `stride` gava portê ya texmînkirî ye; ger nayê texmînkirin, nirxê wê 0 e.

### Peyamên STUNê

`StunReq` daxwaza Binding Request nîşan dide; qadên wê `tx_id` ya 12-byte, `change_ip`, `change_port` û `add_fingerprint` in. `encode_to(&mut buf)` peyamê dinivîse û dirêjahiya wê vedigerîne, `decode_from(pkt)` magic cookie û FINGERPRINT kontrol dike. `StunResp` du cihên vebijarkî yên `mapped` û `other` dihewîne û navgînên kodkirin/kodvekirinê yên wê heman in.

### Nexşandina portê

- `MapRequest` + `MapProtocol`: `encode_natpmp` daxwaza NAT-PMPê diafirîne, `encode_pcp` daxwaza PCPê diafirîne.
- `decode_natpmp_map` / `decode_pcp_map`: bersivê şîrove dikin û `MapLease` an `PcpMapResponse` bidest dixin.
- `renew_after_sec`: li gorî dema kirêyê dema nûkirinê diyar dike.

### Texmînkirina derengiyê

`EwmaRtt` bi `record_ok(rtt_us)` nimûneyên serkeftî kom dike (alpha 1/4 e), bi `record_fail(now_ns)` bi awayekî eksponansiyel xwe paşde dikişîne û dikeve nav serdema aramkirinê, û `in_cooldown` dipirse ka hîn jî di serdema aramkirinê de ye an na.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` nirxa p75-a RTTê digire, 1.5 qat dike û di navbera nirxên diyarkirî de digire; ger tu nimûne tune be, `fallback` vedigerîne.

### Crate-ên têkildar

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): xwendin/nelistina binary û `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): encamên dabeşkirinê bi kar tîne da ku stratejiya derbasbûnê hilbijêre.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): dergehên NATê yên bi 9 rewşan simulasyon dike.
