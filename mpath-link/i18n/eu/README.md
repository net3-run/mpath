# Exekuziorik gabeko datagrama loturak

Transferentzia-geruzatik eta sokeze implementaziotik bereiztutako lotura-modelua definitzen du: `LinkAddr` / `LinkMeta` helbideak, MTU-a eta gaiak deskribatzen dituzte; `AsyncLink` / `OwnedBuf` jabetza-itzulerarekin doan bidatu/jaso asinkronoa deskribatzen dute.

Bide-anitzeko motorrak `LinkAddr`-ren arabera aukeratzen du lotura, `LinkCaps`-en arabera erabakitzen du txostea, GSO, ECN eta MTU detekzioa; ez du oinarria UDP, TCP, erlaga edo memorianeko loopback den jakin behar.

Hisi formatua [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) implementatzen du; gida asinkronoak [hio](https://atomgit.com/net3/hio)-ra konektatu ditzake.

## Erabilera eta interfazeak

```rust
//! `LinkAddr` eta `LinkMeta` eraikitzen eta ediki/dekodi birako demoa.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Bufer berean edikitzean eta dekoditzean, helbidea osorik berreskuratu behar da
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Lotura berdekatzean metainformazio estatikoak behin bete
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

### `LinkAddr` eta `LinkMeta`

`LinkAddr` diseinu uniformea erabiltzen du lotura-helbide mota desbernak adierazteko: `kind`, `port_hint`, 16 byteko `ip` (IPv4 `::ffff:a.b.c.d` gisa gordeta) eta `scope_id`; `ADDR_WIRE_LEN` byte-ko luzeera finkoko edikia.

`unspec(kind)` ordezkarri-helbidea sortzen du; `loopback_v4(port)` `127.0.0.1`-eko IPv4 loopback lotura-helbidea eraikitzen du, probak eta loopback benchmark erabilerarako; `from_socket_addr` / `from_tcp_addr` `SocketAddr`-tik eraikitzen du; `to_socket_addr` UDP/TCP helbideentzat bakarrik ematen du emaitza; `is_v4_mapped` IPv4-mapatu aurrizkia egiaztatzen du.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` helbidea globalki errepikagarria den egiaztatzen dute, pribatu segmentuak, CGNAT, Fake-IP, loopback, lotura-lokalak eta dokumentazio-helbideak baztertuta; `mpath-pubip` eta `mpath-doh` egiaztapen-multzo bera erabiltzen dute.

`LinkMeta` loturaren ondoren ez den aldaketarik jasaten duen deskribapena da: lotura-zenbakia `id`, mota `kind`, gaiak `caps`, pakete bakoitzaren muga `mtu`, GSO segmentu maximoa `gso_max_seg` eta helbide lokala `local`.

### Aukerako IP ediki/dekodi

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` byte batziko familia-marka (`0` / `4` / `6`) + 4/16 byteko helbidea erabiltzen ditu IPv4/IPv6 amaiera aukerakoak edikitzeko; `bbb` eta `msync`-en kudeaketa-plano mezuei berrerabiltzeko.

### `LinkKind` eta `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` eta `Custom` estaltzen ditu; `is_udp` / `is_tcp` / `is_socket` adarretarako (branch).

`LinkCaps` `u16` gai-bituak dira:

- `BATCH_SEND` / `BATCH_RECV`: txoste-bidatu eta jaso.
- `GSO` / `GRO`: bidatzean segmentazio-orria eta jasoan agregazioa.
- `ECN`: irakurriko eta idatziko ECN markeak.
- `IPV6`: IPv6 lotura.
- `LOCAL_ONLY`: lokalean bakarrik erabilgarria.
- `RELIABLE_STREAM`: fidagarriko sekuentzia-korrientea, pakete-mailako birbidalketa eta hesi-kudeaketa saltzatuz.
- `MULTIPLEX_RELAY`: erlaga-multiplexing kate-formatua.
- `MAY_FRAGMENT`: ezin da ziurtatu fragmentatzea, gorakoa MTU detekzioa saltzatuz.

### `RxMeta`

Jaso amaitzeko metainformazioa: `len` byte baliodun kopurua, `src` aurkako helbidea, `gso_seg` agregatu segmentu kopurua, `ecn` ECN bituak, `head` testuingurua-abiada offseta eta `buf_idx` hutsune-erreferentzia. `plain` orri-infoke lehenetsia eraikitzen du.

### `AsyncLink` eta `OwnedBuf`

`OwnedBuf` poolaturiko buferen jabetza abstrakzioa da: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (kapazitatearen nahikoritasunean `false`), `truncate`, `capacity`, eta aukerako `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>`-k ezaugarri hau betetzen du.

`AsyncLink<B: OwnedBuf>` ez da exekuziora lotzen, itzultzen den etorkizuna (future) ez du `Send` murrizketarik:

- `meta`: `&LinkMeta` itzultzen du.
- `send_to(dst, buf)` / `recv_from(buf)`: bidatu/jaso ondoren bufera itzultzen du, `(emaitza, buf)` itzultzen du.
- `recv_meta_from(buf)`: `RxMeta`-kin; `recv_meta_bytes` `BytesMut`-ra zuzenean jaso egiten du, eusteko ez den backendak `Unsupported` itzultzen du.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: blokeorik gabeko bide azkarrak, `None` `WouldBlock` edo eusteko ez dela adierazten.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: goiburua erreserbatzea, tokuan kateatzea eta prest dagoen bufer bidaltzea.
