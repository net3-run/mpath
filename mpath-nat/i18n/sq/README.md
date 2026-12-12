# Klasifikimi i sjelljeve NAT dhe kodimi/dekodimi i STUN

`mpath-nat` është një bibliotekë pa I/O për përcaktimin e NAT-it: ajo i sistematizon adresat e mapuara të zbuluara me anë të testimit STUN në 9 lloje sjelljesh NAT dhe, duke u bazuar në zhvendosjen e portit, përcakton nëse NAT-i simetrik është i parashikueshëm dhe nëse mund të hapet drejtpërdrejt një kanal.

I njëjti crate ofron gjithashtu kodimin/dekodimin e mesazheve të lidhjes STUN sipas RFC 5389, analizimin e mesazheve të mapimit të porteve NAT-PMP dhe PCP, si dhe EWMA dhe llogaritjen e vonesës mbrojtëse për përdorim të përbashkët në testime konkorrente.

## Përdorimi dhe ndërfaqet

```rust
//! Shembull i kodimit/dekodimit të mesazheve të lidhjes STUN dhe i klasifikimit të sjelljeve NAT.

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

  // Kodoni kërkesën dhe lexojeni përgjigjen për të verifikuar përputhjen e FINGERPRINT-it dhe të fushave
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Krijoni një përgjigje që përmban adresën e mapuar dhe dekodojeni atë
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

  // Përcaktoni sjelljen NAT nga rezultatet e vrojtuara: adresa e mapuar mbetet e pandryshuar dhe nuk është pranuar asnjë përgjigje për ndryshimin e IP-së/portit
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

Kodi i plotë gjendet në [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumerim me 9 vlera, në përputhje me RFC 5780 dhe me NAT simetrik me hap të parashikueshëm:

- `OpenInternet`: adresa publike vendase përputhet me adresën e mapuar.
- `NoPat`: IP publike, por porti ndryshohet me një raport 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT konik me mapim të pavarur nga pika përfundimtare; dallimi qëndron në kushtet e filtrimit të hyrjes.
- `Symmetric`: porti i mapuar ndryshon sipas adresës së destinacionit dhe zhvendosja nuk është e parashikueshme.
- `SymUdpFirewall`: lejon vetëm destinacionet që kanë një rekord ekzistues dalës; vetë mapimi nuk ndryshon sipas destinacionit.
- `SymmetricEasyInc`, `SymmetricEasyDec`: portet rriten sipas një hapi të pandryshueshëm pozitiv ose negativ, prandaj janë të parashikueshme dhe mund të përdoren për spërkatjen e porteve.

Mjetë ndihmëse për përcaktimin: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Për serializim përdoren `as_u8` / `from_u8` dhe implementohen `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` merr të gjitha vrojtimet fillestare nga një test:

- `local_addr`: adresa e lidhur vendase.
- `mapped_primary`: adresa e jashtme e raportuar nga pika përfundimtare kryesore e STUN-it.
- `mapped_other`: adresa e mapuar e marrë duke kërkuar nga një pikë tjetër përfundimtare e STUN-it me të njëjtin socket vendas.
- `mapped_stun_li`: disa mapime të pavarura STUN të regjistruara sipas rendit të kërkesave.
- `recv_change_ip_port`, `recv_change_port`: tregojnë nëse kanë mbërritur përgjigjet e RFC 5780 për ndryshimin e IP-së/portit.
- `port_sample_li`: portet e mapuara të marra nga disa lidhje të njëpasnjëshme, për nxjerrjen e hapit.

`NatClassifier::classify(&input)` kthen `NatReport { nat, mapped, stride }`. `stride` është hapi i portit i nxjerrë; nëse nuk mund të nxirret, vlera është 0.

### Mesazhet STUN

`StunReq` përfaqëson një Binding Request; fushat e tij janë `tx_id` prej 12 bajtësh, `change_ip`, `change_port` dhe `add_fingerprint`. `encode_to(&mut buf)` shkruan mesazhin në buffer dhe kthen gjatësinë e tij, ndërsa `decode_from(pkt)` verifikon magic cookie-n dhe FINGERPRINT-in. `StunResp` përmban dy pika përfundimtare opsionale, `mapped` dhe `other`, dhe përdor të njëjtat ndërfaqe kodimi/dekodimi.

### Mapimi i porteve

- `MapRequest` + `MapProtocol`: `encode_natpmp` gjeneron një kërkesë NAT-PMP, ndërsa `encode_pcp` gjeneron një kërkesë PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analizojnë përgjigjen për të marrë `MapLease` ose `PcpMapResponse`.
- `renew_after_sec`: llogarit kohën e rinovimit sipas afatit të qirasë.

### Vlerësimi i vonesës

`EwmaRtt` përdor `record_ok(rtt_us)` për të përfshirë mostrat e suksesshme (me alpha 1/4), `record_fail(now_ns)` për të hyrë në një fazë ftohjeje me shmangie eksponenciale, ndërsa `in_cooldown` kontrollon nëse faza e ftohjes vazhdon ende.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` merr p75 të RTT-së, e shumëzon me 1.5 dhe e kufizon brenda intervalit të dhënë, për ta përdorur si vonesë mbrojtëse për kërkesat konkorrente; kur nuk ka mostra, kthen `fallback`.

### Crate-t përkatëse

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): leximi/shkrimi binar dhe `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): përdor rezultatet e klasifikimit për të zgjedhur strategjinë e hapjes së kanaleve.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simulon një gateway NAT me 9 gjendje.
