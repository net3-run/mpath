# NAT darbības veidu klasifikācija un STUN kodēšana/dekodēšana

`mpath-nat` ir bez I/O darbības NAT noteikšanas bibliotēka: tā apstrādā ar STUN testēšanu iegūtos mapētos adreses datus 9 NAT darbības veidos un, pamatojoties uz ostas nobīdi, nosaka, vai simetriskās NAT ostas ir prognozējamas un vai iespējams veikt tiešu caururbšanu.

Tajā pašā crate ir pieejama arī RFC 5389 STUN saistījuma ziņojumu kodēšana/dekodēšana, NAT-PMP un PCP ostu mapēšanas ziņojumu analīze, kā arī EWMA un aizkaves kompensācijas aprēķini, ko var izmantot vienlaikus veiktām testēšanām.

## Izmantošana un saskarne

```rust
//! Demonstrē STUN saistījuma ziņojumu kodēšanu/dekodēšanu un NAT darbības veidu klasifikāciju.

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

  // Kodē pieprasījumu un nolasītā atbildē pārbauda, vai FINGERPRINT un lauki sakrīt
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Izveido atbildi ar mapēto adresi un dekodē to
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

  // Noteic NAT darbības veidu, pamatojoties uz novērojumiem: mapētā adrese nemainās un netiek saņemta atbilde ar mainītu IP/ostu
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

Pilno kodu skatiet [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

9 vērtību enumerācija, kas atbilst RFC 5780 un simetriskajai NAT ar prognozējamu soli:

- `OpenInternet`: lokālā publiskā adrese sakrīt ar mapēto adresi.
- `NoPat`: publiskais IP, taču osta tiek pārveidota attiecībā 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: konusa tipa NAT ar no galapunkta neatkarīgu mapēšanu; tās atšķiras pēc ienākošo datagrammu filtrēšanas nosacījumiem.
- `Symmetric`: mapētā osta mainās atkarībā no mērķa adreses, un tās nobīdi nav iespējams prognozēt.
- `SymUdpFirewall`: ļauj cauri tikai tādiem mērķiem, kuriem jau ir izejošs ieraksts; pati mapētā adrese atkarībā no mērķa nemainās.
- `SymmetricEasyInc`, `SymmetricEasyDec`: osta palielinās vai samazinās ar fiksētu pozitīvu/negatīvu soli, tādēļ to var prognozēt un izmantot ostu izsmidzināšanai.

Noteikšanas palīgfunkcijas: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serializācijai izmanto `as_u8` / `from_u8`; tiek īstenotas `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` pieņem visus vienas testēšanas sākotnējos novērojumus:

- `local_addr`: lokālā saistījuma adrese.
- `mapped_primary`: galvenā STUN galapunkta ziņotā ārējā adrese.
- `mapped_other`: mapētā adrese, kas iegūta, pieprasot no otra STUN galapunkta, izmantojot to pašu lokālo socket.
- `mapped_stun_li`: vairāki neatkarīgi STUN mapējumi, kas reģistrēti vaicājumu secībā.
- `recv_change_ip_port`, `recv_change_port`: norāda, vai ir saņemtas RFC 5780 atbildes ar mainītu IP/ostu vai tikai mainītu ostu.
- `port_sample_li`: mapēto ostu secība, kas iegūta, vairākkārt secīgi saistoties; tā tiek izmantota ostas soļa noteikšanai.

`NatClassifier::classify(&input)` atgriež `NatReport { nat, mapped, stride }`. `stride` ir noteiktais ostas solis; ja to nav iespējams noteikt, tas ir 0.

### STUN ziņojumi

`StunReq` apzīmē Binding Request; tā lauki ir 12 baitu `tx_id`, `change_ip`, `change_port` un `add_fingerprint`. `encode_to(&mut buf)` ieraksta ziņojumu buferī un atgriež tā garumu, bet `decode_from(pkt)` pārbauda magic cookie un FINGERPRINT. `StunResp` satur divus opcionālus galapunktus — `mapped` un `other` — un izmanto tās pašas kodēšanas/dekodēšanas saskarnes.

### Ostu mapēšana

- `MapRequest` + `MapProtocol`: `encode_natpmp` ģenerē NAT-PMP pieprasījumu, bet `encode_pcp` — PCP pieprasījumu.
- `decode_natpmp_map` / `decode_pcp_map`: analizē atbildes un iegūst `MapLease` vai `PcpMapResponse`.
- `renew_after_sec`: norāda atjaunošanas laiku, pamatojoties uz nomas termiņu.

### Aizkaves novērtēšana

`EwmaRtt` ar `record_ok(rtt_us)` apkopo veiksmīgos paraugus (alpha ir 1/4), ar `record_fail(now_ns)` eksponenciāli palielina aizkavi un pāriet atdzesēšanas režīmā, bet `in_cooldown` pārbauda, vai atdzesēšanas režīms joprojām ir aktīvs.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` ņem RTT p75 kvantili, reizinot to ar 1,5, un ierobežo rezultātu noteiktajā diapazonā; tas tiek izmantots kā aizkaves kompensācija vienlaicīgiem pieprasījumiem. Ja paraugu nav, tiek atgriezts `fallback`.

### Saistītie crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): bināro datu lasīšana, rakstīšana un `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): izmanto klasifikācijas rezultātus, lai izvēlētos caururbšanas stratēģiju.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simulē 9 stāvokļu NAT vārteju.
