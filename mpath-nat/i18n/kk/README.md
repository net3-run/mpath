# NAT мінез-құлқысының жіктелуі және STUN кодтау-кодтан шығару

`mpath-nat` — I/O операциясыз NAT анықтау кітапханасы: ол STUN тексеруі арқылы алынған карталанған мекенжайларды 9 түрлі NAT мінез-құлқысына жіктейді және порт ауытқуына қарай симметриялы NAT-тың болжамдалу мүмкіндігін, тікелей тесіп өтуге жарамдылығын анықтайды.

Осы crate ішінде RFC 5389 STUN байланысу пакеттерін кодтау-кодтан шығару, NAT-PMP және PCP порт карталау пакеттерін талдау, сондай-ақ қатар жүргізілетін тексерулерде қайта пайдалануға арналған EWMA мен хедж-кідірісін есептеу құралдары да бар.

## Пайдалану және интерфейстер

```rust
//! STUN байланысу пакеттерін кодтау-кодтан шығару және NAT мінез-құлқысын жіктеу мысалы.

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

  // Сұрауды кодтап, қайта оқу арқылы FINGERPRINT пен өрістердің сәйкестігін тексеру
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Карталанған мекенжайды қамтитын жауапты құрастырып, оны кодтан шығару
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

  // Бақылау нәтижелеріне сүйене отырып NAT мінез-құлқысын анықтау: карталау өзгермеген және IP/портты ауыстыру туралы жауап келмеген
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

Толық кодты [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) мекенжайынан қараңыз.

### `NatType`

RFC 5780 стандартына және болжамды қадамды симметриялы NAT-қа сәйкес келетін 9 мәнді энумератор:

- `OpenInternet`: жергілікті жалпыға қолжетімді мекенжай карталанған мекенжаймен сәйкес келеді.
- `NoPat`: жалпыға қолжетімді IP-адрес бар, алайда порт 1:1 режимінде өзгертілген.
- `FullCone`, `Restricted`, `PortRestricted`: кіру сүзгілерінің шарттарымен ғана ажыратылатын, ұш нүктеге тәуелсіз карталау қолданатын конустық NAT.
- `Symmetric`: карталанған порт мақсат мекенжайына қарай өзгереді, ал ауытқуын болжау мүмкін емес.
- `SymUdpFirewall`: тек бұрын шығу жазбасы бар мақсаттарға пакет өткізеді, бірақ карталау мақсат мекенжайына қарай өзгермейді.
- `SymmetricEasyInc`, `SymmetricEasyDec`: порт белгілі бір оң/теріс қадаммен өседі немесе кемиді, сондықтан болжамдалып, порттарды таратуға пайдалануға болады.

Анықтауға көмектесетін қосымша тәсілдер: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Сериялау үшін `as_u8` / `from_u8` пайдаланылады және `Encode` / `Decode` іске асырылған.

### `NatClassifier`

`NatProbeInput` бір рет жүргізілген тексерудің барлық бастапқы бақылау деректерін қабылдайды:

- `local_addr`: жергілікті байланысу мекенжайы.
- `mapped_primary`: негізгі STUN ұш нүктесі хабарлаған сыртқы мекенжай.
- `mapped_other`: бір жергілікті сокеттен екінші STUN ұш нүктесіне сұрау жіберу арқылы алынған карталау.
- `mapped_stun_li`: сұрау реті бойынша жазылған бірнеше дербес STUN карталауы.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 стандартына сәйкес IP-адрес немесе портты ауыстыру туралы жауап пакеттерінің келген-келмегені.
- `port_sample_li`: бірнеше рет ретімен байланысу арқылы алынған карталанған порттар тізімі; қадамды анықтау үшін пайдаланылады.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` нәтижесін қайтарады. `stride` — анықталған порт қадамы, ал оны анықтау мүмкін болмаса, 0 болады.

### STUN пакеттері

`StunReq` Binding Request пакетін білдіреді; оның өрістері — 12 байттық `tx_id`, `change_ip`, `change_port` және `add_fingerprint`. `encode_to(&mut buf)` пакетті буферге жазып, оның ұзындығын қайтарады, ал `decode_from(pkt)` magic cookie мен FINGERPRINT-ті тексереді. `StunResp` екі опциялық ұш нүктені — `mapped` пен `other`-ді қамтиды және оның кодтау-кодтан шығару интерфейсі де дәл сондай.

### Порт карталау

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP сұрауын, ал `encode_pcp` PCP сұрауын жасайды.
- `decode_natpmp_map` / `decode_pcp_map`: жауаптарды талдап, `MapLease` немесе `PcpMapResponse` нәтижесін алады.
- `renew_after_sec`: жалға беру мерзіміне сәйкес қайта жаңарту уақытын есептейді.

### Кідірісті бағалау

`EwmaRtt` сәтті өлшемдерді `record_ok(rtt_us)` арқылы біріктіреді (alpha = 1/4), ал `record_fail(now_ns)` экспоненциалды кейін шегініп, салқындату режиміне өтеді; `in_cooldown` әлі салқындату режимінде екенін тексереді.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT-тің p75 шамасын 1.5-ке көбейтіп, берілген аралыққа салады және оны қатар жіберілетін сұраулардың хедж-кідірісі ретінде пайдаланады; өлшемдер болмаса, `fallback` мәнін қайтарады.

### Байланысты crate-тар

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): бинарлық деректерді оқу-жазу және `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): жіктеу нәтижелеріне сүйене отырып, тесіп өту стратегиясын таңдайды.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): NAT шлюзінің 9 күйін модельдейді.
