# Tu têkiliya pakêtên dema-avahî tune ye

Ji bo qata veguhastinê modelek têkiliyê pênase dike ku ji pêkanîna soketan veqetandî ye: `LinkAddr` / `LinkMeta` navnîşan, MTU û kapasîteyan rave dikin; `AsyncLink` / `OwnedBuf` jî veguhastin û wergirtina asînkron bi vegerandina xwedîtiyê rave dikin.

Motora pir-riyê li gorî `LinkAddr` têkiliyê hilbijêre û li gorî `LinkCaps` biryarê li ser komekirinê, GSO, ECN û keşfandina MTU-yê dide; ne hewce ye bizane ku qata binîn UDP, TCP, relê an jî lûpika bîranînê ye.

Formata xêzê ji aliyê [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ve tê pêkanîn; ajokarên asînkron dikarin bi [hio](https://atomgit.com/net3/hio) ve werin girêdan.

## Bikaranîn û navgîn

```rust
//! Nîşandan ji bo avakirin û kodkirin-kodvekirina herdualî ya `LinkAddr` û `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Piştî kodkirinê, ji heman tamponê ve kodvekirin divê navnîşan bi tevahî vegerîne
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Dema têkiliyê girêdidin, agahiyên metayî yên statîk tenê carekê têne dagirtin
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

### `LinkAddr` û `LinkMeta`

`LinkAddr` bi rêya veavakirineke yekgirtî cûrbecûr navnîşanên têkiliyê nîşan dide: `kind`, `port_hint`, 16 bayt `ip` (IPv4 wek `::ffff:a.b.c.d` tê hilanîn) û `scope_id`; bi dirêjahiyeke sabît wek `ADDR_WIRE_LEN` bayt tê kodkirin.

`unspec(kind)` navnîşaneke cihgir diafirîne; `loopback_v4(port)` navnîşaneke têkiliya lûpika IPv4 ya `127.0.0.1` diafirîne, ku ji bo ceribandin û pîvanên lûpikê tê bikaranîn; `from_socket_addr` / `from_tcp_addr` ji `SocketAddr` diafirînin; `to_socket_addr` tenê ji bo navnîşanên UDP/TCP encam vedigere; `is_v4_mapped` diyar dike ka pêşgirê IPv4-mapped heye an na.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` diyar dikin ka navnîşan ji bo hemû cîhanê rêkêşbar e an na; torên taybet, CGNAT, Fake-IP, lûpik, têkiliyên tenê-herêmî û navnîşanên belgeyê derdixin; `mpath-pubip` û `mpath-doh` jî vê pergala nirxandinê ji nû ve bi kar tînin.

`LinkMeta` ravekirineke piştî girêdanê êdî naguhere ye: hejmara têkiliyê `id`, cure `kind`, kapasîte `caps`, sînorê her pakêtê `mtu`, hejmara herî zêde ya parçeyên GSO `gso_max_seg` û navnîşana herêmî `local`.

### Kodkirin-kodvekirina IP-yê ya vebijarkî

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` bi nîşaneya 1 baytî ya malbatê (`0` / `4` / `6`) + 4/16 baytên navnîşanê dawiya IPv4/IPv6 ya vebijarkî kod dikin an jî kodvedikin; ev ji bo pakêtên rûyê kontrolê yên `bbb` û `msync` tê ji nû ve bikaranîn.

### `LinkKind` û `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` û `Custom` dihewîne; `is_udp` / `is_tcp` / `is_socket` ji bo şaxkirinê tên bikaranîn.

`LinkCaps` bîtên kapasîteyê yên `u16` in:

- `BATCH_SEND` / `BATCH_RECV`: veguhastin û wergirtina komî.
- `GSO` / `GRO`: rakirina barê parçekirinê di veguhastinê de û kombînkirin di wergirtinê de.
- `ECN`: xwendin û nivîsandina nîşaneyên ECN.
- `IPV6`: têkiliya IPv6.
- `LOCAL_ONLY`: tenê li ser makîneya herêmî berdest e.
- `RELIABLE_STREAM`: veguhêzereke herikîna pêbawer û rêzkirî; dubarekirina di asta pakêtê de û kontrola tijebariyê derbas dike.
- `MULTIPLEX_RELAY`: formata çarçoveya relê ya pir-vekirî.
- `MAY_FRAGMENT`: ne mimkun e garantî bide ku parçebûn nebe; keşfandina MTU-yê ya ber bi jor ve derbas dike.

### `RxMeta`

Agahiyên metayî yên temamkirina wergirtinê: `len` hejmara baytên derbasdar, `src` navnîşana aliyê din, `gso_seg` hejmara parçeyên kombûyî, `ecn` bîtên ECN, `head` dûrahiya destpêkê ya nivîsa sade û `buf_idx` hejmara cihê tamponê. `plain` nirxê bingehîn ê bê agahiyên rakirina barê diafirîne.

### `AsyncLink` û `OwnedBuf`

`OwnedBuf` abstraksiyona xwedîtiyê ya tamponên ji komê ye: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (dema kapasîte kêm be `false` vedigere), `truncate`, `capacity`, û bi vebijarkî `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` vê taybetmendiyê pêk aniye.

`AsyncLink<B: OwnedBuf>` bi dema-avahî ve nayê girêdan û future-a ku vedigere sînordariya `Send` nîne:

- `meta`: `&LinkMeta` vedigere.
- `send_to(dst, buf)` / `recv_from(buf)`: piştî veguhastin an wergirtinê tampon vedigerînin û `(encam, buf)` vedigerînin.
- `recv_meta_from(buf)`: bi `RxMeta` re; `recv_meta_bytes` rasterast di `BytesMut` de digire, aliyên paşîn ên ku piştgirî nadin `Unsupported` vedigerînin.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: rêyên bilez ên ne-bloker; `None` tê wateya `WouldBlock` an jî piştgirî tune ye.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: rezervkirina serê tamponê, pakêtkirina li cihê xwe û şandina tamponên amadekirî.
