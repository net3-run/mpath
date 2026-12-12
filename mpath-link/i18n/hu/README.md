# Futásidő nélküli datagram-lánc

A szállítási réteg számára definiált láncmodell, amely elválasztja a csatlakozást a csatoló-megvalósítástól: a `LinkAddr` / `LinkMeta` a címet, az MTU-t és a képességeket írja le, az `AsyncLink` / `OwnedBuf` pedig a tulajdonjog-visszaadásra épülő aszinkron küldést és fogadást.

A többutas motor a `LinkAddr` alapján választ láncot, a `LinkCaps` alapján pedig eldönti a kötegelt feldolgozást, a GSO-t, az ECN-t és az MTU-feltárást; nem kell tudnia, hogy az alsó réteg UDP, TCP, relé vagy memóriahurok-e.

A vonalformátumot a [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) valósítja meg; az aszinkron meghajtó a [hio](https://atomgit.com/net3/hio) rendszerhez kapcsolható.

## Használat és interfész

```rust
//! Bemutatja a `LinkAddr` és a `LinkMeta` létrehozását, valamint az irányonkénti kódolását és dekódolását.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // A kódolás után ugyanabból a pufferből történő dekódoláskor a címnek teljesen vissza kell állnia.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // A lánc csatolásakor egyszer kell kitölteni a statikus metaadatokat.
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

### `LinkAddr` és `LinkMeta`

A `LinkAddr` egységes elrendezéssel képviseli a különféle lánc-címeket: `kind`, `port_hint`, 16 bájtos `ip` (IPv4 esetén `::ffff:a.b.c.d` formában), valamint `scope_id`; rögzített hosszúságú kódolása `ADDR_WIRE_LEN` bájtot foglal.

Az `unspec(kind)` helyettesítő címet hoz létre; a `loopback_v4(port)` a `127.0.0.1` IPv4-es hurok-lánc-címét állítja elő, tesztelésre és hurok-összehasonlításra; a `from_socket_addr` / `from_tcp_addr` a `SocketAddr` alapján hozza létre; a `to_socket_addr` csak UDP- és TCP-címek esetén ad eredményt; az `is_v4_mapped` megállapítja, hogy a cím IPv4-mapping-előtagot tartalmaz-e.

Az `is_public_ipv4` / `is_public_ipv6` / `is_public_ip` megállapítja, hogy a cím globálisan elérhető-e, kizárva a magánhálózatokat, a CGNAT-ot, a Fake-IP-t, a hurok-címeket, a link-helyi címeket és a dokumentációs címeket; a `mpath-pubip` és az `mpath-doh` ezt az ellenőrzést is használja.

A `LinkMeta` a csatolás után már nem változó leírás: `id` láncazonosító, `kind` típus, `caps` képességek, `mtu` egyetlen csomag maximális mérete, `gso_max_seg` a GSO maximális szegmensszáma, valamint `local` helyi cím.

### Opcionális IP-kódolás és -dekódolás

Az `encode_opt_ip(ip, w)` / `decode_opt_ip(r)` egy 1 bájtos családjelölssel (`0` / `4` / `6`) és 4/16 bájtos címmel kódolja az opcionális IPv4/IPv6 végpontokat; ezt a `bbb` és az `msync` vezérlési szintű csomagjai is használják.

### `LinkKind` és `LinkCaps`

A `LinkKind` a következőket foglalja magában: `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` és `Custom`; az `is_udp` / `is_tcp` / `is_socket` az elágazásokhoz szolgál.

A `LinkCaps` egy `u16`-os képességbitmező:

- `BATCH_SEND` / `BATCH_RECV`: kötegelt küldés és fogadás.
- `GSO` / `GRO`: küldési szegmensenkénti leterhelés (offload) és fogadási aggregálás.
- `ECN`: az ECN-jelölések olvasása és írása.
- `IPV6`: IPv6-lánc.
- `LOCAL_ONLY`: csak helyileg érhető el.
- `RELIABLE_STREAM`: megbízható, rendezett áramláshordozó; kihagyja a csomagszintű újrapróbálkozást és a torlódásvezérlést.
- `MULTIPLEX_RELAY`: relé multiplexált keretformátum.
- `MAY_FRAGMENT`: nem garantálható a fragmentációmentesség; kihagyja a felfelé irányuló MTU-feltárást.

### `RxMeta`

A fogadás befejezésének metaadatai: `len` érvényes bájtok száma, `src` a másik végpont címe, `gso_seg` az aggregált szegmensek száma, `ecn` az ECN-bit, `head` a tisztaszöveg kezdőeltolása, valamint `buf_idx` a résszámindex. A `plain` leterhelés nélküli alapértelmezett értéket hoz létre.

### `AsyncLink` és `OwnedBuf`

A `OwnedBuf` a pufferelt tár tulajdonjogi absztrakciója: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (kisebb kapacitás esetén `false` értéket ad vissza), `truncate`, `capacity`, valamint opcionálisan `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. A `Vec<u8>` már megvalósítja ezt a traitet.

A `AsyncLink<B: OwnedBuf>` nem kötődik futásidőhöz, a visszaadott future nem rendelkezik `Send`-korlátozással:

- `meta`: visszaadja a `&LinkMeta` értéket.
- `send_to(dst, buf)` / `recv_from(buf)`: küldés vagy fogadás után visszaadja a pufferet, és `(eredmény, buf)` értéket ad vissza.
- `recv_meta_from(buf)`: `RxMeta`-t is tartalmaz; a `recv_meta_bytes` közvetlenül `BytesMut`-ba fogad, a nem támogatott háttérrendszerek pedig `Unsupported` értéket adnak vissza.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: nem blokkoló gyors útvonalak; a `None` azt jelzi, hogy `WouldBlock` vagy a művelet nem támogatott.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: előfoglalja a fejlécet, helyben becsomagolja, illetve elküldi az előkészített pufferet.
