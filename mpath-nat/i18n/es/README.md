# Clasificación del comportamiento NAT y codificación/decodificación de STUN

`mpath-nat` es una biblioteca de detección de NAT sin E/S: organiza las direcciones de mapeo obtenidas mediante sondeos STUN en 9 tipos de comportamiento NAT y, a partir del desplazamiento de puerto, determina si un NAT simétrico es predecible y si se puede realizar un hole punching directo.

El mismo crate también proporciona codificación y decodificación de mensajes de Binding de STUN según RFC 5389, análisis de mensajes de mapeo de puertos NAT-PMP y PCP, además de EWMA y cálculo de retardo de cobertura para reutilizar sondeos concurrentes.

## Uso e interfaz

```rust
//! Ejemplo de codificación/decodificación de mensajes de Binding de STUN y clasificación del comportamiento NAT.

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

  // Codificar una solicitud y volver a leerla para verificar que FINGERPRINT y los campos coincidan
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Construir una respuesta que incluya la dirección de mapeo y decodificarla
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

  // Determinar el comportamiento NAT a partir de las observaciones: el mapeo no cambia y no se recibe ninguna respuesta con cambio de IP o puerto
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

El código completo está en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumeración de 9 valores, alineada con RFC 5780 y con NAT simétricos de paso predecible:

- `OpenInternet`: la dirección pública local coincide con la dirección de mapeo.
- `NoPat`: IP pública, pero el puerto se reescribe 1:1.
- `FullCone`, `Restricted` y `PortRestricted`: NAT de cono con mapeo independiente del extremo; se diferencian por las condiciones de filtrado entrante.
- `Symmetric`: el puerto de mapeo varía según la dirección de destino y el desplazamiento no es predecible.
- `SymUdpFirewall`: solo permite tráfico hacia destinos que ya tienen un registro de salida; el mapeo en sí no varía según el destino.
- `SymmetricEasyInc` y `SymmetricEasyDec`: el puerto aumenta o disminuye según un paso fijo, por lo que es predecible y puede usarse para port spraying.

Ayuda para la determinación: `is_open`, `is_cone`, `is_easy_sym` e `is_symmetric`. Para la serialización, se usan `as_u8` y `from_u8`, y se implementan `Encode` y `Decode`.

### `NatClassifier`

`NatProbeInput` recibe todas las observaciones brutas de un sondeo:

- `local_addr`: dirección de vinculación local.
- `mapped_primary`: dirección externa reportada por el extremo STUN principal.
- `mapped_other`: mapeo obtenido al solicitar un segundo extremo STUN desde el mismo socket local.
- `mapped_stun_li`: múltiples mapeos STUN independientes registrados según el orden de las consultas.
- `recv_change_ip_port` y `recv_change_port`: indican si llegaron los paquetes de respuesta con cambio de IP o de puerto de RFC 5780.
- `port_sample_li`: puertos de mapeo obtenidos mediante varias vinculaciones sucesivas, usados para inferir el paso.

`NatClassifier::classify(&input)` devuelve un `NatReport { nat, mapped, stride }`. `stride` es el paso de puerto inferido; si no se puede inferir, es 0.

### Mensajes STUN

`StunReq` representa un Binding Request; sus campos son `tx_id` de 12 bytes, `change_ip`, `change_port` y `add_fingerprint`. `encode_to(&mut buf)` escribe el mensaje y devuelve su longitud, mientras que `decode_from(pkt)` valida el magic cookie y FINGERPRINT. `StunResp` incluye dos extremos opcionales, `mapped` y `other`, y ofrece las mismas interfaces de codificación y decodificación.

### Mapeo de puertos

- `MapRequest` + `MapProtocol`: `encode_natpmp` genera una solicitud NAT-PMP y `encode_pcp` genera una solicitud PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analizan la respuesta y obtienen un `MapLease` o un `PcpMapResponse`.
- `renew_after_sec`: calcula el momento en que debe renovarse el mapeo según su duración.

### Estimación del retardo

`EwmaRtt` reduce las muestras válidas mediante `record_ok(rtt_us)` (con alpha = 1/4); `record_fail(now_ns)` entra en un período de enfriamiento con retroceso exponencial, e `in_cooldown` consulta si todavía se está en enfriamiento.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` toma el p75 de los RTT, lo multiplica por 1.5 y lo limita dentro del intervalo especificado para usarlo como retardo de cobertura en solicitudes concurrentes; si no hay muestras, devuelve `fallback`.

### Crates relacionados

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): lectura y escritura binarias, además de `Encode` y `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): selecciona estrategias de hole punching según los resultados de la clasificación.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simula puertas de enlace NAT con 9 estados.
