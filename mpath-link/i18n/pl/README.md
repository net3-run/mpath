# Łańcuch pakietowy bez warstwy wykonania

Definiuje dla warstwy transportowej model łańcucha oddzielony od implementacji gniazd: `LinkAddr` / `LinkMeta` opisują adres, MTU i możliwości, a `AsyncLink` / `OwnedBuf` opisują asynchroniczne wysyłanie i odbieranie z przekazaniem własności.

Silnik wielodrożny wybiera łańcuch na podstawie `LinkAddr`, a na podstawie `LinkCaps` decyduje o przetwarzaniu wsadowym, GSO, ECN i sondowaniu MTU, nie musząc wiedzieć, czy warstwą dolną jest UDP, TCP, przekaźnik czy pętla pamięci.

Format liniowy jest zaimplementowany w [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); sterowniki asynchroniczne mogą być podłączone do [hio](https://atomgit.com/net3/hio).

## Użycie i interfejsy

```rust
//! Demonstruje konstruowanie oraz kodowanie i dekodowanie w obie strony `LinkAddr` i `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Po zakodowaniu i zdekodowaniu z tego samego bufora adres powinien zostać w pełni odtworzony
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Podczas wiązania łańcucha jednorazowo wypełnia się statyczne metadane
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` i `LinkMeta`

`LinkAddr` używa jednolitego układu do reprezentacji różnych adresów łańcuchów: `kind`, `port_hint`, 16 bajtów `ip` (IPv4 zapisywane jako `::ffff:a.b.c.d`) oraz `scope_id`; kodowanie o stałej długości zajmuje `ADDR_WIRE_LEN` bajtów.

`unspec(kind)` generuje adres zastępczy; `loopback_v4(port)` konstruuje adres łańcucha pętli zwrotnej IPv4 `127.0.0.1` do testów i benchmarków pętli zwrotnej; `from_socket_addr` / `from_tcp_addr` tworzą adres z `SocketAddr`; `to_socket_addr` zwraca wynik tylko dla adresów UDP/TCP; `is_v4_mapped` sprawdza prefiks mapowania IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` sprawdzają, czy adres jest globalnie routowalny, wykluczając sieci prywatne, CGNAT, Fake-IP, pętlę zwrotną, adresy link-local i adresy dokumentacyjne; `mpath-pubip` i `mpath-doh` korzystają z tego samego zestawu sprawdzeń.

`LinkMeta` to opis, który po związaniu nie ulega zmianie: numer łańcucha `id`, typ `kind`, możliwości `caps`, maksymalny rozmiar pojedynczego pakietu `mtu`, maksymalna liczba segmentów GSO `gso_max_seg` oraz lokalny adres `local`.

### Opcjonalne kodowanie i dekodowanie IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` używają 1-bajtowego znacznika rodziny (`0` / `4` / `6`) oraz 4/16 bajtów adresu do kodowania opcjonalnych punktów końcowych IPv4/IPv6, co pozwala na ponowne wykorzystanie komunikatów płaszczyzny sterowania w `bbb` i `msync`.

### `LinkKind` i `LinkCaps`

`LinkKind` obejmuje `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` i `Custom`; `is_udp` / `is_tcp` / `is_socket` służą do rozgałęziania.

`LinkCaps` to 16-bitowe bity możliwości:

- `BATCH_SEND` / `BATCH_RECV`: wysyłanie i odbieranie wsadowe.
- `GSO` / `GRO`: odciążenie segmentacji przy wysyłaniu i agregacja przy odbiorze.
- `ECN`: możliwość odczytu i zapisu znaczników ECN.
- `IPV6`: łańcuch IPv6.
- `LOCAL_ONLY`: dostępny tylko lokalnie.
- `RELIABLE_STREAM`: nośnik niezawodnego, uporządkowanego strumienia; pomija ponowną wysyłkę na poziomie pakietu i kontrolę przepustowości.
- `MULTIPLEX_RELAY`: format ramek z multipleksowaniem w przekaźniku.
- `MAY_FRAGMENT`: nie można zagwarantować braku fragmentacji; pomija sondowanie MTU w górę.

### `RxMeta`

Metadane po zakończeniu odbioru: `len` — liczba ważnych bajtów, `src` — adres zdalny, `gso_seg` — liczba segmentów agregacji, `ecn` — bity ECN, `head` — przesunięcie początku danych jawnych oraz `buf_idx` — indeks gniazda. `plain` tworzy domyślną wartość bez informacji o odciążeniu.

### `AsyncLink` i `OwnedBuf`

`OwnedBuf` to abstrakcja własności bufora z puli: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (zwraca `false` przy niewystarczającej pojemności), `truncate`, `capacity` oraz opcjonalne `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` już implementuje tę cechę.

`AsyncLink<B: OwnedBuf>` nie wiąże się z konkretnym runtime'em, a zwracane future nie mają ograniczenia `Send`:

- `meta`: zwraca `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: po wysłaniu lub odbiorze zwracają bufor; zwracają `(wynik, buf)`.
- `recv_meta_from(buf)`: odbiera wraz z `RxMeta`; `recv_meta_bytes` odbiera dane bezpośrednio do `BytesMut`, a backendy, które tego nie obsługują, zwracają `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: szybkie ścieżki nieblokujące; `None` oznacza `WouldBlock` lub brak obsługi.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: rezerwują nagłówek, opakowują dane w miejscu oraz wysyłają przygotowany bufor.
