# Klasifiko de NAT-agado kaj kodado/malkodado de STUN

`mpath-nat` estas sen I/O biblioteko por NAT-determino: ĝi ordigas la mapitajn adresojn ricevitajn per STUN-ekzameno al 9 specoj de NAT-agado, kaj laŭ la porta ofseto ĝi determinas, ĉu simetria NAT estas antaŭvidebla kaj ĉu oni povas rekte fari portpafadon.

La sama crate ankaŭ provizas kodadon/malkodadon de STUN-ligaj mesaĝoj laŭ RFC 5389, analizadon de mapaj mesaĝoj de NAT-PMP kaj PCP, kaj EWMA-kalkulojn kaj kontraŭbalancan prokraston por reuzado inter samtempaj ekzamenoj.

## Uzo kaj interfaco

```rust
//! Ekzemplo pri kodado/malkodado de STUN-ligaj mesaĝoj kaj klasifiko de NAT-agado.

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

  // Kodu peton kaj relegu ĝin por kontroli, ĉu FINGERPRINT kaj kampoj kongruas.
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Konstruu respondon portantan mapitan adreson kaj malkodu ĝin.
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

  // Determinu la NAT-agadon laŭ la observoj: la mapo restas senŝanĝa kaj neniu respondo pri ŝanĝo de IP/porto estis ricevita.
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

La kompleta kodo troviĝas ĉe [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumo kun 9 valoroj, kongrua kun RFC 5780 kaj simetria NAT kun antaŭvidebla paŝo:

- `OpenInternet`: la loka publika adreso kaj la mapita adreso estas identaj.
- `NoPat`: publika IP-adreso, sed la porto estas 1:1-rekreskita.
- `FullCone`, `Restricted`, `PortRestricted`: konusaj NAT-oj kun mapo sendependa de la fino; la diferenco kuŝas en la kondiĉoj de enirfiltrado.
- `Symmetric`: la mapita porto ŝanĝiĝas laŭ la celadreso, kaj la ofseto estas neantaŭvidebla.
- `SymUdpFirewall`: ĝi permesas nur cellokojn jam registritajn en eliraj registroj; la mapo mem ne ŝanĝiĝas laŭ la celo.
- `SymmetricEasyInc`, `SymmetricEasyDec`: la porto kreskas laŭ fiksa pozitiva/negativa paŝo, do ĝi estas antaŭvidebla kaj povas esti uzata por portpafado.

Aldona helpo por determinado: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Por seriado uzu `as_u8` / `from_u8`; ili efektivigas `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` ricevas ĉiujn krudajn observojn de unu ekzameno:

- `local_addr`: la loka ligita adreso.
- `mapped_primary`: la ekstera adreso raportita de la ĉefa STUN-fino.
- `mapped_other`: la mapo ricevita post peto al dua STUN-fino per la sama loka soketo.
- `mapped_stun_li`: pluraj sendependaj STUN-mapoj registritaj laŭ la ordo de la demandoj.
- `recv_change_ip_port`, `recv_change_port`: ĉu la respondoj pri ŝanĝo de IP/porto laŭ RFC 5780 atingis.
- `port_sample_li`: la mapitaj portoj ricevitaj per pluraj sinsekvaj ligoj, uzataj por dedukti la paŝon.

`NatClassifier::classify(&input)` returnas `NatReport { nat, mapped, stride }`. `stride` estas la deduktita portpaŝo; se ĝi ne povas esti deduktita, ĝi estas 0.

### STUN-mesaĝoj

`StunReq` reprezentas Binding Request; ĝiaj kampoj estas 12-bajta `tx_id`, `change_ip`, `change_port` kaj `add_fingerprint`. `encode_to(&mut buf)` skribas la mesaĝon kaj returnas ĝian longon; `decode_from(pkt)` kontrolas la magic cookie kaj FINGERPRINT. `StunResp` portas du eblojn, `mapped` kaj `other`, kaj ĝiaj kodaj/malkodaj interfacoj estas samaj.

### Portmapado

- `MapRequest` + `MapProtocol`: `encode_natpmp` generas NAT-PMP-peton, kaj `encode_pcp` generas PCP-peton.
- `decode_natpmp_map` / `decode_pcp_map`: analizas la respondon kaj ricevas `MapLease` aŭ `PcpMapResponse`.
- `renew_after_sec`: donas la tempon por renovigo laŭ la lizperiodo.

### Prokrasttaksado

`EwmaRtt` uzas `record_ok(rtt_us)` por kunigi sukcesajn specimenojn (alfa estas 1/4), `record_fail(now_ns)` por eksponente retiriĝi en malvarmigan periodon, kaj `in_cooldown` por kontroli, ĉu ĝi ankoraŭ estas en tiu periodo.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` prenas la 75-an percentilon de RTT, multiplikas ĝin per 1.5 kaj limigas ĝin inter la donitaj intervaloj; ĝi estas uzata kiel kontraŭbalanca prokrasto por samtempaj petoj. Se neniuj specimenoj ekzistas, ĝi returnas `fallback`.

### Rilataj crate-oj

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binara legado/skribado kaj `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): elektas strategion por portpafado laŭ la klasifikaj rezultoj.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simulas NAT-pordon kun 9 statoj.
