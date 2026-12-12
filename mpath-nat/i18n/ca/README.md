# Classificació del comportament NAT i codificació/descodificació de STUN

`mpath-nat` és una biblioteca sense E/S per determinar el tipus de NAT: organitza les adreces de mapeig obtingudes mitjançant proves STUN en 9 tipus de comportament NAT i, a partir del desplaçament dels ports, determina si un NAT simètric és previsible i si es pot fer forat directament.

El mateix crate també ofereix codificació i descodificació de paquets de vinculació STUN segons l’RFC 5389, anàlisi de paquets de mapeig de ports NAT-PMP i PCP, i càlculs d’EWMA i de retard de cobertura per reutilitzar en proves simultànies.

## Ús i interfície

```rust
//! Demostra la codificació i descodificació de paquets de vinculació STUN i la classificació del comportament NAT.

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

  // Codifica la sol·licitud i torna-la a llegir per verificar que el FINGERPRINT i els camps coincideixin
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Construeix una resposta que conté l’adreça de mapeig i descodifica-la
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

  // Determina el comportament NAT a partir de les observacions: el mapeig no canvia i no s’ha rebut cap resposta amb canvi d’IP o de port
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

El codi complet es troba a [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumeració de 9 valors, alineada amb l’RFC 5780 i amb NAT simètrics de pas previsible:

- `OpenInternet`: l’adreça pública local coincideix amb l’adreça de mapeig.
- `NoPat`: IP pública, però el port es reescriu en una relació 1:1.
- `FullCone`, `Restricted` i `PortRestricted`: NAT de con amb mapeig independent de l’extrem; es diferencien per les condicions de filtratge entrant.
- `Symmetric`: el port de mapeig varia segons l’adreça de destinació i el desplaçament no és previsible.
- `SymUdpFirewall`: només permet trànsit de destinacions que ja tenen un registre de sortida; el mapeig en si no varia segons la destinació.
- `SymmetricEasyInc` i `SymmetricEasyDec`: el port augmenta segons un pas fix positiu o negatiu, de manera que és previsible i es pot utilitzar per a l’escampament de ports.

Ajudants de classificació: `is_open`, `is_cone`, `is_easy_sym` i `is_symmetric`. Per a la serialització, ofereixen `as_u8` / `from_u8`, i implementen `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` rep totes les observacions originals d’una prova:

- `local_addr`: adreça local vinculada.
- `mapped_primary`: adreça externa notificada per l’extrem STUN principal.
- `mapped_other`: mapeig obtingut quan el mateix socket local sol·licita un segon extrem STUN.
- `mapped_stun_li`: múltiples mapejos STUN independents registrats segons l’ordre de les consultes.
- `recv_change_ip_port` i `recv_change_port`: indiquen si han arribat els paquets de resposta amb canvi d’IP o de port definits per l’RFC 5780.
- `port_sample_li`: ports de mapeig obtinguts mitjançant múltiples vinculacions seqüencials, utilitzats per inferir el pas.

`NatClassifier::classify(&input)` retorna `NatReport { nat, mapped, stride }`. `stride` és el pas de port inferit; si no es pot inferir, és 0.

### Paquets STUN

`StunReq` representa un Binding Request; els seus camps són `tx_id` de 12 bytes, `change_ip`, `change_port` i `add_fingerprint`. `encode_to(&mut buf)` escriu el paquet i retorna-ne la longitud, mentre que `decode_from(pkt)` valida el magic cookie i el FINGERPRINT. `StunResp` conté dos extrems opcionals, `mapped` i `other`, i ofereix les mateixes interfícies de codificació i descodificació.

### Mapeig de ports

- `MapRequest` + `MapProtocol`: `encode_natpmp` genera una sol·licitud NAT-PMP i `encode_pcp` genera una sol·licitud PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analitzen la resposta i obtenen un `MapLease` o un `PcpMapResponse`.
- `renew_after_sec`: calcula el moment de renovació a partir del termini de lloguer.

### Estimació del retard

`EwmaRtt` combina mostres vàlides mitjançant `record_ok(rtt_us)` (amb alpha = 1/4), entra en període de refredament amb retrocés exponencial mitjançant `record_fail(now_ns)` i permet consultar si encara es troba en refredament amb `in_cooldown`.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` pren el percentil 75 dels RTT, el multiplica per 1,5 i el limita dins del rang especificat per utilitzar-lo com a retard de cobertura en sol·licituds simultànies; si no hi ha mostres, retorna `fallback`.

### Crates relacionats

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): lectura i escriptura binàries, i `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): utilitza els resultats de la classificació per seleccionar una estratègia de forat.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simula passarel·les NAT amb 9 estats.
