# Clasificación do comportamento NAT e codificación/decodificación de STUN

`mpath-nat` é unha biblioteca sen E/S para determinar o tipo de NAT: organiza as direccións de mapeo obtidas mediante sondaxes STUN en 9 comportamentos NAT e, segundo o desprazamento do porto, determina se un NAT simétrico é predecible e se se pode realizar directamente un hole punching.

O mesmo crate tamén ofrece codificación e decodificación de mensaxes de ligazón STUN segundo o RFC 5389, análise de mensaxes de mapeo de portos NAT-PMP e PCP, así como EWMA e cálculo de atraso de cobertura para reutilizar en sondaxes concurrentes.

## Uso e interfaces

```rust
//! Demostración da codificación/decodificación de mensaxes de ligazón STUN e da clasificación do comportamento NAT.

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

  // Codificar a solicitude e reler a resposta para comprobar que o FINGERPRINT e os campos coinciden
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Construír unha resposta que inclúa a dirección de mapeo e decodificala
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

  // Determinar o comportamento NAT a partir das observacións: o mapeo permanece igual e non se recibiu ningunha resposta con cambio de IP ou porto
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

O código completo está en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumeración con 9 valores, aliñada co RFC 5780 e cos NAT simétricos con paso predecible:

- `OpenInternet`: a dirección pública local coincide coa dirección de mapeo.
- `NoPat`: IP pública, pero o porto reescríbese nunha relación 1:1.
- `FullCone`, `Restricted` e `PortRestricted`: NAT de cono cun mapeo independente do extremo; diferéncianse polas condicións de filtrado entrante.
- `Symmetric`: o porto de mapeo cambia segundo a dirección de destino e o desprazamento non é predecible.
- `SymUdpFirewall`: só permite o tráfico cara aos destinos que xa teñen un rexistro de saída; o mapeo en si non cambia segundo o destino.
- `SymmetricEasyInc` e `SymmetricEasyDec`: o porto aumenta nun paso fixo positivo ou negativo, polo que é predecible e pode empregarse para o disparo de portos.

Auxiliares de determinación: `is_open`, `is_cone`, `is_easy_sym` e `is_symmetric`. Para a serialización, úsanse `as_u8` / `from_u8` e implémentanse `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` recibe todas as observacións brutas dunha única sondaxe:

- `local_addr`: dirección de ligazón local.
- `mapped_primary`: dirección externa comunicada polo extremo STUN principal.
- `mapped_other`: mapeo obtido solicitando un segundo extremo STUN desde o mesmo socket local.
- `mapped_stun_li`: múltiples mapeos STUN independentes rexistrados segundo a orde das consultas.
- `recv_change_ip_port` e `recv_change_port`: indican se chegaron as respostas con cambio de IP ou de porto do RFC 5780.
- `port_sample_li`: portos de mapeo obtidos mediante varias ligazóns sucesivas, empregados para inferir o paso.

`NatClassifier::classify(&input)` devolve `NatReport { nat, mapped, stride }`. `stride` é o paso de porto inferido; se non se pode inferir, é 0.

### Mensaxes STUN

`StunReq` representa un Binding Request; os seus campos son o `tx_id` de 12 bytes, `change_ip`, `change_port` e `add_fingerprint`. `encode_to(&mut buf)` escribe a mensaxe e devolve a súa lonxitude, mentres que `decode_from(pkt)` comproba o magic cookie e o FINGERPRINT. `StunResp` inclúe dous extremos opcionais, `mapped` e `other`, e dispón das mesmas interfaces de codificación e decodificación.

### Mapeo de portos

- `MapRequest` + `MapProtocol`: `encode_natpmp` xera unha solicitude NAT-PMP e `encode_pcp` xera unha solicitude PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analizan a resposta para obter un `MapLease` ou un `PcpMapResponse`.
- `renew_after_sec`: calcula o momento de renovación segundo o período de alugueiro.

### Estimación do atraso

`EwmaRtt` combina as mostras válidas mediante `record_ok(rtt_us)` (con alpha igual a 1/4); `record_fail(now_ns)` entra nun período de revescemento exponencial, e `in_cooldown` consulta se aínda se está nese período.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` toma o p75 do RTT, multiplícao por 1,5 e comprémelo dentro do intervalo especificado para empregalo como atraso de cobertura nas solicitudes concurrentes; se non hai mostras, devolve `fallback`.

### Crates relacionados

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): lectura/escrita binaria e `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): selecciona a estratexia de hole punching segundo os resultados da clasificación.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simula unha pasarela NAT con 9 estados.
