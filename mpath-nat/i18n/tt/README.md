# NAT төяшләрен аерып кару һәм STUN кодлау/декодлау

`mpath-nat` — I/O-сыз NAT ачыклау кибетмәсе: STUN тикшерүләрдән табылган карталанган адресларны 9 төр NAT төяшенә җыя, порт офсыгы буенча симметрик NAT карашлыга биреп буламы, турыдан-туры шомарта алырга мөмкинме икәнен ачыклый.

Шу ук crate-та RFC 5389 STUN бәйләү мәгълүматларын кодлау/декодлау, NAT-PMP һәм PCP порт карталаштыру мәгълүматларын ачыклау, шулай ук параллель тикшерүләрдә яңадан кулланылырга мөмкин булган EWMA һәм хедж чикләрен исәпләү дә бирелә.

## Куллану һәм интерфейслар

```rust
//! STUN бәйләү мәгълүматларын кодлау/декодлау һәм NAT төяшен аерып караны күрсәтә.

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

  // Сорауны кодла һәм кире укы, FINGERPRINT һәм кырлар туры килүен тикшерең
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Карталанган адрес белән җавап төзегең һәм декодлагыз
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

  // Кузәтү нәтиҗәләре буенча NAT төяшен ачыклагыз: карталаш үзгәрмәгән һәм IP/порт үзгәртү җавабы алмаган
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

Тулы кодны [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) файлында карагыз.

### `NatType`

9 кыйммәтле enum, RFC 5780 һәм карашлыга биреп булган адым белән симметрик NAT-ка туры килә:

- `OpenInternet`: җирле җитди челтәр адрессы карталанган адрес белән бер.
- `NoPat`: җитди челтәр IP, ләкин порт 1:1 үзгәртелгән.
- `FullCone`, `Restricted`, `PortRestricted`: ноктага бәйле булмаган карталашлы конус NAT, аермасы керү фильтрлавы шартларында.
- `Symmetric`: карталанган порт максат адрес белән үзгәрә, офсык карашлыга бирелми.
- `SymUdpFirewall`: бары тик чыгу язмасы бар максатларга генә йөртә, карталаш үзе максат белән үзгәрми.
- `SymmetricEasyInc`, `SymmetricEasyDec`: порт билгеле уң/тискәре адым белән артучан/кимүче, карашлыга бирелә һәм порт бушатырга кулланыла.

Ачыклау ярдәмчеләре: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Сериализация өчен `as_u8` / `from_u8`, `Encode` / `Decode` гамәлләре.

### `NatClassifier`

`NatProbeInput` бер тикшерүнең бөтен тирән кузәтүләрен кабул итә:

- `local_addr`: җирле бәйләү адресы.
- `mapped_primary`: төп STUN ноктасы хәбәр иткән тышкы адрес.
- `mapped_other`: шул ук җирнең сокетыннан икенче STUN ноктасына сорав җибәрелеп табылган карталаш.
- `mapped_stun_li`: сорав тәртибе буенча теркәлгән берничә аерым STUN карталашы.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 IP/порт үзгәртү җавабы килдеме.
- `port_sample_li`: берничә тапкыр тәртип белән бәйләнгәндә алынган карталанган портлар, адымны ачыклау өчен.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` кайтара. `stride` — ачыкланган порт адымы, ачыклап булмаганда 0.

### STUN мәгълүматлары

`StunReq` Binding Request-не аңлата, кырлары 12 байт `tx_id`, `change_ip`, `change_port` һәм `add_fingerprint`. `encode_to(&mut buf)` мәгълүмат яза һәм озынлыгын кайтара, `decode_from(pkt)` magic cookie һәм FINGERPRINT-ны тикшерә. `StunResp` `mapped` һәм `other` ике мөмкин ноктасын йөртә, кодлау/декодлау интерфейсы шул ук.

### Порт карталаштыру

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP сорау ясый, `encode_pcp` PCP сорау ясый.
- `decode_natpmp_map` / `decode_pcp_map`: җавапларны ачыклый, `MapLease` яки `PcpMapResponse` ала.
- `renew_after_sec`: ялгыш вакыты буенча яңарту вакытын бирә.

### Чикләрне бәяләү

`EwmaRtt` `record_ok(rtt_us)` белән уңышлы үрнәкләрне кысышта (alpha 1/4), `record_fail(now_ns)` экспоненциаль кире авыш белән салкынга керә, `in_cooldown` салкын хәлендәме икәнен тикшерә.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT-нең p75-н 1.5 кә тапкырлый, бирелгән аралыкта кыстыра, параллель сорауларның хедж чиге итеп куллана; үрнәк юк икәндә `fallback` кайтара.

### Бәйле crate-лар

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): икелек укып-язу һәм `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ачыклау нәтиҗәләре буенча шомарта алу стратегиясен сайлый.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 хәле NAT торабын модельләштерә.
