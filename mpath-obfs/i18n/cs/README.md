# Maskování paketů a demultiplexování na základě `ihash`

`mpath-obfs` poskytuje pro vícekolejový přenos lehké maskování toků, ověření integrity tagů a směrování relací s `O(1)` na sdílených portech. Ve spojení s [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) lze přímo obalit libovolnou asynchronní linku s nulovým kopírováním.

Protokol nabízí dva pevné formáty hlaviček: režim maskování toků `ihash` má 20 bajtů (`wire_sid(8) | nonce(8) | tag(4)`), režim AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) má 32 bajtů (s přidaným 16bajtovým autentizačním tagem). Oba podporují demultiplexování relací s `O(1)` na sdílených pevných portech.

## Porovnání výkonu

${ ./bench/overview.md }

## Použití a rozhraní

```rust
//! Ukázka maskování na místě pomocí `ObfsKey`, rozpoznávání relací s `O(1)` a demaskování na místě.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Maskování prostého textu na místě a zápis maskovací hlavičky a ověřovacího tagu do prvních 20 bajtů
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Multiplexer sdílených portů dokáže s O(1) extrahovat identifikátor relace, aniž by uchovával kompletní stav relace
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Ověření tagu a obnovení prostého textu na místě
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Úplný kód najdete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` a formát rámce

- `ObfsKey::from_uuid(uuid)`: odvozuje z 16bajtového UUID relace ID pro směrování relace, osivo tagu a sůl pro generování nonce.
- `ObfsKey::peek_session_id(pkt)`: obnoví `session_id()` z 20bajtové hlavičky bez dešifrování užitečné daty.
- `seal_in_place` / `seal_into`: v režimu `ihash` generují směrově rozlišující nonce, klíčový tok XOR a 32bitový tag; po zapnutí AEAD prostřednictvím `ObfsMode` jsou k dispozici také `seal_aead_in_place`, `seal_aead256_in_place` a `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: ověřují ID relace a 32bitový tag a demaskují data na místě.
- `open_in_place_table`: k výše uvedenému ověření přidává směrový bit a tabulku replik pro více odesílatelů, což je vhodné pro servery, které pro různé cesty roamingu jedné relace používají jednu tabulku.

### Obalovač linek `ObfsLink`

Implementuje trait `AsyncLink<B>` z [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Při přijímání i odesílání probíhá zpracování a ověření přímo v `OwnedBuf` vráceném volajícím, bez přidělování dalších vyrovnávacích pamětí na haldě.
- `recv_meta_bytes` provádí demaskování přímo v `BytesMut`, přičemž segmenty GRO sdílejí stejnou přijímací paměť; `try_recv_mmsg` po místním ověření předává data bez přesunu prostřednictvím `RxMeta::head` a `buf_idx`.
- Pomocí `new_aead`, `new_aead256`, `new_aead256_shared` a `new_aegis` lze zapnout AES-128-GCM, směrový AES-256-GCM se sdílenými rotačními klíči nebo AEGIS-128L; odpovídajícím způsobem jsou k dispozici `open_aead_in_place`, `open_aead256_in_place` a `open_aegis_in_place`.
- Všechny konstruktory výchoze zapínají směrové ověření a 2048bitové posuvné okno pro repliky; tabulka replik se podle potřeby rozšiřuje od 8 odesílatelů, což pokrývá vícekolejové přenosy a sondy pro průraz NAT na straně serveru. Funkci `without_replay_guard` lze použít k vypnutí pouze tehdy, pokud vyšší vrstva již provádí obdobné ověření.
- Všechny konstruktory pomocí `getrandom` přidělí každé lince nezávislé 23bitové ID odesílatele, takže sesterské cesty jedné relace nebudou sdílet nonce; `with_tx_ctr` přepíše pouze 40 nejnižších bitů pořadového čísla paketu a po jeho vyčerpání vrátí `mpath_link::Error::NonceExhausted`.
- Transparentně předává schopnost `send_many` a hromadného odesílání pomocí Linux GSO na nižší úrovni linky.

## Podrobnosti hodnocení výkonu

${ ./bench/detail.md }
