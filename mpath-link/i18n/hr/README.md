# Veze za datagramske pakete bez izvršnog vremena

Definira model veze odvojen od implementacije soketa za transportni sloj: `LinkAddr` / `LinkMeta` opisuju adresu, MTU i mogućnosti, a `AsyncLink` / `OwnedBuf` opisuju asinkroni prijenos i primanje s vraćanjem vlasništva.

Višestruki putni mehanizam bira poveznicu prema `LinkAddr`, a na temelju `LinkCaps` odlučuje o grupnoj obradi, GSO-u, ECN-u i ispitivanju MTU-a, bez potrebe znati je li donji sloj UDP, TCP, relacija ili memorijska petlja.

Format linije implementira [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); asinkroni upravljač može se povezati s [hio](https://atomgit.com/net3/hio).

## Upotreba i sučelja

```rust
//! Demonstrira izradu te enkodiranje i dekodiranje u oba smjera za `LinkAddr` i `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Nakon enkodiranja, dekodiranjem iz istog spremnika adresa bi se trebala potpuno obnoviti.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Pri povezivanju veze statički se metapodaci unose jednom.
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

`LinkAddr` jedinstvenim rasporedom predstavlja različite adrese veza: `kind`, `port_hint`, 16 bajtova `ip` (IPv4 se sprema kao `::ffff:a.b.c.d`) i `scope_id`, a fiksno kodiranje zauzima `ADDR_WIRE_LEN` bajtova.

`unspec(kind)` stvara adresu-mjesto za zauzimanje; `loopback_v4(port)` konstruira IPv4 adresu povratne petlje `127.0.0.1` za testiranje i referentne testove petlje; `from_socket_addr` / `from_tcp_addr` konstruiraju adresu iz `SocketAddr`; `to_socket_addr` vraća rezultat samo za UDP/TCP adrese; `is_v4_mapped` provjerava IPv4 preslikani prefiks.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` provjeravaju je li adresa globalno usmjeriva, izuzimajući privatne segmente, CGNAT, Fake-IP, povratnu petlju, lokalne veze i dokumentacijske adrese; `mpath-pubip` i `mpath-doh` ponovno koriste isti skup provjera.

`LinkMeta` je opis koji se nakon povezivanja više ne mijenja: identifikator veze `id`, tip `kind`, mogućnosti `caps`, maksimalna veličina paketa `mtu`, najveći broj GSO segmenata `gso_max_seg` i lokalna adresa `local`.

### Opcionalno enkodiranje i dekodiranje IP adresa

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` koriste 1-bajtovnu oznaku obitelji (`0` / `4` / `6`) + 4/16 bajtova adrese za kodiranje opcionalnih IPv4/IPv6 krajnjih točaka, što kontrolnim porukama `bbb` i `msync` omogućuje ponovnu upotrebu.

### `LinkKind` i `LinkCaps`

`LinkKind` obuhvaća `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` i `Custom`; `is_udp` / `is_tcp` / `is_socket` služe za grananje.

`LinkCaps` je `u16` skup bitova mogućnosti:

- `BATCH_SEND` / `BATCH_RECV`: grupni prijenos i primanje.
- `GSO` / `GRO`: isključivanje segmentacije pri slanju i agregacija pri primanju.
- `ECN`: mogućnost čitanja i zapisivanja ECN oznaka.
- `IPV6`: IPv6 veza.
- `LOCAL_ONLY`: dostupna samo na lokalnom računalu.
- `RELIABLE_STREAM`: pouzdan i uređen nosač tokova, preskače ponavljanje na razini paketa i upravljanje gužvom.
- `MULTIPLEX_RELAY`: format okvira za relacijski multipleks.
- `MAY_FRAGMENT`: fragmentacija se ne može zajamčiti, preskače se ispitivanje MTU-a prema gore.

### `RxMeta`

Metapodaci o dovršetku primanja: `len` broj važećih bajtova, `src` adresa suprotnog kraja, `gso_seg` broj agregiranih segmenata, `ecn` ECN bitovi, `head` početni pomak nešifriranih podataka i `buf_idx` indeks utora. `plain` konstruira zadane vrijednosti bez informacija o isključivanju.

### `AsyncLink` i `OwnedBuf`

`OwnedBuf` apstrakcija je vlasništva nad buferima iz pulja: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (vraća `false` ako nema dovoljno prostora), `truncate`, `capacity` te opcionalno `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` već implementira ovaj interfejs.

`AsyncLink<B: OwnedBuf>` ne veže se za vrijeme izvršavanja, a vraćeni future nema ograničenje `Send`:

- `meta`: vraća `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: nakon prijenosa ili primanja vraća bufer i vraća `(rezultat, buf)`.
- `recv_meta_from(buf)`: donosi `RxMeta`; `recv_meta_bytes` izravno prima u `BytesMut`, a nepodržani backend vraća `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: neblokirajući brzi putovi; `None` označava `WouldBlock` ili nepodržanost.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: rezervira prostor na početku, enkodira na mjestu i šalje već pripremljene bufore.
