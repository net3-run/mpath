# Ofuscación e desmultiplexión de paquetes baseada en `ihash`

`mpath-obfs` ofrece ofuscación lixeira de fluxos, verificación de integridade das etiquetas e enrutamento de sesións `O(1)` en portas compartidas para transmisión multipath; combinado con [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), pode encapsular directamente calquera enlace asíncrono sen copia.

O protocolo ofrece dous encabezados fixos: o modo de ofuscación de fluxos `ihash` ten 20 bytes (`wire_sid(8) | nonce(8) | tag(4)`), mentres que os modos AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) teñen 32 bytes (inclúen ademais unha etiqueta de autenticación de 16 bytes). Ambos permiten a desmultiplexión de sesións `O(1)` en portas fixas compartidas.

## Comparación de rendemento

${ ./bench/overview.md }

## Uso e interfaces

```rust
//! Demostración da encapsulación in situ de `ObfsKey`, identificación de sesións `O(1)` e desencapsulación in situ.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Ofusca in situ o texto plano e escribe o encabezado de ofuscación e a etiqueta de verificación nos primeiros 20 bytes
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // O reutilizador de portas compartidas pode extraer o identificador da sesión en O(1) sen manter o estado completo da sesión
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Verifica a etiqueta e restaura in situ o fragmento de texto plano
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

O código completo está en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` e formato das tramas

- `ObfsKey::from_uuid(uuid)`: deriva o ID de enrutamento da sesión, a semente da etiqueta e o sal do nonce a partir dun UUID de sesión de 16 bytes.
- `ObfsKey::peek_session_id(pkt)`: recupera `session_id()` a partir do encabezado de 20 bytes sen descifrar a carga útil.
- `seal_in_place` / `seal_into`: no modo `ihash`, xeran un nonce diferenciado por dirección, un fluxo de clave XOR e unha etiqueta de 32 bits; cando `ObfsMode` activa AEAD, tamén ofrecen `seal_aead_in_place`, `seal_aead256_in_place` e `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: verifican o ID da sesión e a etiqueta de 32 bits, e desofuscan in situ.
- `open_in_place_table`: engade á verificación anterior un bit de dirección e unha táboa de repeticións para múltiples emissores, axeitada para que o servidor reutilice unha única táboa para as rutas de roaming dunha mesma sesión.

### Envoltorio de enlace `ObfsLink`

Implementa a traxecto `AsyncLink<B>` de [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- As operacións de envío e recepción realízanse in situ e con verificación dentro do `OwnedBuf` proporcionado polo chamador, sen asignar búferes adicionais no montón.
- `recv_meta_bytes` desencapsula directamente in situ sobre un `BytesMut`, de modo que os fragmentos GRO compartan a mesma memoria de recepción; `try_recv_mmsg`, tras a verificación in situ, fai unha entrega sen desprazamento mediante `RxMeta::head` e `buf_idx`.
- Mediante `new_aead`, `new_aead256`, `new_aead256_shared` e `new_aegis` pódense activar AES-128-GCM, AES-256-GCM direccional con claves rotativas compartidas ou AEGIS-128L, ofrecendo respectivamente `open_aead_in_place`, `open_aead256_in_place` e `open_aegis_in_place`.
- Todos os construtores activan por defecto a verificación de dirección e unha xanela deslizante de repetición de 2048 bits; a táboa de repetición crece segundo a necesidade a partir de 8 remitentes, cubrindo a multipatía e a dispersión da detección de buratos no lado do servidor. Só se debe desactivar mediante `without_replay_guard` cando a capa superior xa realize unha verificación equivalente.
- Todos os construtores asignan mediante `getrandom` un ID de remitente independente de 23 bits a cada enlace, para que as rutas irmás dunha mesma sesión non reutilicen o nonce; `with_tx_ctr` só sobrescribe os 40 bits inferiores do número de paquete e, cando se esgota, devolve `mpath_link::Error::NonceExhausted`.
- Transmite sen modificacións a capacidade de envío por lotes `send_many` do enlace subxacente e o GSO de Linux.

## Detalles da avaliación de rendemento

${ ./bench/detail.md }
