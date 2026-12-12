# Ofuscamiento y desmultiplexión de paquetes basado en `ihash`

`mpath-obfs` proporciona ofuscación ligera de flujos, verificación de integridad de etiquetas y enrutamiento de sesiones `O(1)` en puertos compartidos para transmisiones multipath; en combinación con [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) permite envolver directamente cualquier enlace asíncrono sin copia de datos.

El protocolo ofrece dos formatos fijos de encabezado: el modo de ofuscación de flujo `ihash` ocupa 20 bytes (`wire_sid(8) | nonce(8) | tag(4)`), y los modos AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) ocupan 32 bytes (con una etiqueta de autenticación adicional de 16 bytes); ambos admiten la desmultiplexión de sesiones `O(1)` en puertos fijos compartidos.

## Comparación de rendimiento

${ ./bench/overview.md }

## Uso e interfaz

```rust
//! Ejemplo de encapsulación in situ con `ObfsKey`, identificación de sesión `O(1)` y desencapsulación in situ.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Ofusca el texto plano in situ y escribe el encabezado de ofuscación y la etiqueta de verificación en los primeros 20 bytes
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // El multiplexor de puertos compartidos puede extraer el identificador de sesión en O(1) sin mantener el estado completo de la sesión
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Verifica la etiqueta y restaura el slice de texto plano in situ
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

El código completo está en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` y formato de tramas

- `ObfsKey::from_uuid(uuid)`: deriva el ID de enrutamiento de sesión, la semilla de etiqueta y la sal de aleatoriedad a partir de un UUID de sesión de 16 bytes.
- `ObfsKey::peek_session_id(pkt)`: recupera `session_id()` a partir del encabezado de 20 bytes sin descifrar la carga útil.
- `seal_in_place` / `seal_into`: en el modo `ihash`, genera un nonce diferenciado por dirección, un flujo de clave XOR y una etiqueta de 32 bits; cuando `ObfsMode` activa AEAD, también se proporcionan `seal_aead_in_place`, `seal_aead256_in_place` y `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: verifica el ID de sesión y la etiqueta de 32 bits, y elimina la ofuscación in situ.
- `open_in_place_table`: añade al esquema anterior un bit de dirección y una tabla de reenvío para múltiples remitentes, adecuado para que el servidor reutilice una única tabla en rutas de itinerancia de la misma sesión.

### Envoltorio de enlace `ObfsLink`

Implementa el rasgo `AsyncLink<B>` de [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- El envío y la recepción se procesan y verifican in situ dentro de un `OwnedBuf` proporcionado por el llamador, sin asignar búferes adicionales en el montón.
- `recv_meta_bytes` desincapsula directamente en un `BytesMut`; los segmentos GRO comparten la misma memoria de recepción; `try_recv_mmsg` verifica in situ y entrega sin copia mediante `RxMeta::head` y `buf_idx`.
- Mediante `new_aead`, `new_aead256`, `new_aead256_shared` y `new_aegis` se pueden activar AES-128-GCM, AES-256-GCM direccional con clave rotativa compartida o AEGIS-128L, con los correspondientes `open_aead_in_place`, `open_aead256_in_place` y `open_aegis_in_place`.
- Todos los constructores habilitan por defecto la verificación de dirección y una ventana deslizante de reenvío de 2048 bits; la tabla de reenvío crece a partir de 8 remitentes según sea necesario, cubriendo el abanico de rutas multipath y sondas de perforación NAT del servidor. Solo se debe desactivar con `without_replay_guard` si la capa superior ya realiza una verificación equivalente.
- Todos los constructores asignan mediante `getrandom` un ID de remitente independiente de 23 bits para cada enlace, de modo que las rutas hermanas de una misma sesión no reutilicen el nonce; `with_tx_ctr` solo sobrescribe los 40 bits inferiores del número de secuencia del paquete y, al agotarse, devuelve `mpath_link::Error::NonceExhausted`.
- Transmite sin modificaciones las capacidades de envío por lotes `send_many` y GSO de Linux del enlace subyacente.

## Detalle de la evaluación de rendimiento

${ ./bench/detail.md }
