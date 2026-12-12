# Obfuscacja pakietów i demultipleksacja oparta na `ihash`

`mpath-obfs` zapewnia lekką obfuskację strumieni, weryfikację integralności tagów oraz routowanie sesji w czasie `O(1)` na współdzielonym porcie dla transmisji wielościeżkowej. W połączeniu z [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) może bezpośrednio opakować dowolny asynchroniczny łańcuch bez kopiowania danych.

Protokół oferuje dwa stałe formaty nagłówka: tryb obfuskacji strumieni `ihash` ma 20 bajtów (`wire_sid(8) | nonce(8) | tag(4)`), a tryb AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) — 32 bajty (z dodatkowym 16-bajtowym tagiem uwierzytelniającym). Oba obsługują demultipleksację sesji w czasie `O(1)` przy współdzielonym stałym porcie.

## Porównanie wydajności

${ ./bench/overview.md }

## Użycie i interfejsy

```rust
//! Prezentacja pakowania w miejscu, identyfikacji sesji w czasie `O(1)` oraz odblokowywania w miejscu dla `ObfsKey`.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Obfuskuj tekst jawny w miejscu i zapisz nagłówek obfuskacyjny wraz z tagiem kontrolnym w pierwszych 20 bajtach
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Multipleksor współdzielonego portu potrafi w czasie `O(1)` wyodrębnić identyfikator sesji bez utrzymywania pełnego stanu sesji
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Zweryfikuj tag i przywróć w miejscu fragment tekstu jawnego
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Pełny kod znajduje się w [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` i format ramki

- `ObfsKey::from_uuid(uuid)`: wyprowadza identyfikator routingu sesji, ziarno tagu oraz sól do nonce z 16-bajтового UUID sesji.
- `ObfsKey::peek_session_id(pkt)`: odczytuje `session_id()` z 20-bajtowego nagłówka bez deszyfrowania ładunku.
- `seal_in_place` / `seal_into`: w trybie `ihash` generuje nonce rozróżniający kierunek, strumień klucza XOR oraz 32-bitowy tag; gdy `ObfsMode` włącza AEAD, dostępne są również `seal_aead_in_place`, `seal_aead256_in_place` i `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: weryfikuje identyfikator sesji i 32-bitowy tag, a następnie usuwa obfuskację w miejscu.
- `open_in_place_table`: oprócz powyższej weryfikacji dodaje bit kierunku oraz tabelę antyreplay dla wielu nadawców; nadaje się do serwera, który dla tej samej sesji współdzieli jedną tabelę na ścieżki roamingowe.

### Opakowanie łańcucha `ObfsLink`

Implementuje cechę `AsyncLink<B>` z [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Przesyłanie i odbiór odbywają się w miejscu w `OwnedBuf` zwróconym przez wywołującego, bez dodatkowego alokowania buforów na stercie.
- `recv_meta_bytes` odblokowuje dane bezpośrednio w `BytesMut`, a segmenty GRO współdzielą tę samą pamięć odbiorczą; `try_recv_mmsg` po weryfikacji w miejscu przekazuje dane bez kopiowania za pośrednictwem `RxMeta::head` i `buf_idx`.
- Poprzez `new_aead`, `new_aead256`, `new_aead256_shared` i `new_aegis` można włączyć odpowiednio AES-128-GCM, kierunkowe AES-256-GCM ze współdzielonym kluczem rotacyjnym lub AEGIS-128L, a także skorzystać z `open_aead_in_place`, `open_aead256_in_place` i `open_aegis_in_place`.
- Wszystkie konstruktory domyślnie włączają weryfikację kierunku oraz 2048-bitowe okno ślizgowe antyreplay. Tabela antyreplay jest rozszerzana w miarę potrzeby od 8 nadawców, obejmując wielościeżkowość serwera oraz rozgałęzienia sondowania NAT. `without_replay_guard` należy używać wyłącznie wtedy, gdy warstwa wyższa już wykonuje odpowiadającą weryfikację.
- Wszystkie konstruktory za pomocą `getrandom` przydzielają każdemu łańcuchowi niezależny 23-bitowy identyfikator nadawcy, dzięki czemu ścieżki poboczne tej samej sesji nie współdzielą nonce; `with_tx_ctr` nadpisuje wyłącznie dolne 40 bitów numeru pakietu, a po jego wyczerpaniu zwraca `mpath_link::Error::NonceExhausted`.
- Transparentnie przekazuje możliwość `send_many` oraz wsadowego wysyłania GSO na poziomie Linux z niższego łańcucha.

## Szczegóły oceny wydajności

${ ./bench/detail.md }
