# රන්ටයිම් නොමැති දැටාග්‍රැම් ලින්ක්

ප්‍රවාහන තට්ටුව සඳහා සොකට් ක්‍රියාන්විතයෙන් වෙන් කර ඇති ලින්ක් ආකෘතියක් නිර්වචනය කරයි: `LinkAddr` / `LinkMeta` ලිපිනය, MTU සහ හැකියාවන් විස්තර කරන අතර, `AsyncLink` / `OwnedBuf` හිමිකම ආපසු භාර දෙන ආකාරයේ අසමකාලීන ප්‍රේෂණය සහ ග්‍රහණය විස්තර කරයි.

බහු-පථ එන්ජිම `LinkAddr` අනුව ලින්ක් තෝරාගෙන, `LinkCaps` අනුව බැච් ප්‍රසේෂණය, GSO, ECN සහ MTU සෝදිසි බැලීම තීරණය කරයි; යටතේ UDP, TCP, රිලේ හෝ මතක ලූප් වන බව දැනගැනීම අවශ්‍ය නැත.

වයර් ආකෘතිය [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) මඟින් ක්‍රියාන්විත කරයි; අසමකාලීන ධාවකය [hio](https://atomgit.com/net3/hio) සමඟ සම්බන්ධ කළ හැකිය.

## භාවිතය සහ අතුරුමුහුණත

```rust
//! `LinkAddr` සහ `LinkMeta` ගොඩනඟා, ඒවා දෙපසට කේතනය/විකේතනය කිරීම පෙන්වා දෙයි.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // කේතනය කළ පසු එකම බෆරයෙන් විකේතනය කළ විට ලිපිනය සම්පූර්ණයෙන්ම ප්‍රතිස්ථාපනය විය යුතුය
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // ලින්ක් බැඳීමේදී ස්ථාවර මෙටා දත්ත එකවර පුරවයි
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

### `LinkAddr` සහ `LinkMeta`

`LinkAddr` විවිධ ලින්ක් ලිපින එකම සැලසුමකින් නිරූපණය කරයි: `kind`, `port_hint`, බයට් 16ක `ip` (IPv4 `::ffff:a.b.c.d` ලෙස ගබඩා කෙරේ) සහ `scope_id`; නියත-දිග කේතනය `ADDR_WIRE_LEN` බයට් වේ.

`unspec(kind)` ස්ථානගත ලිපිනයක් ජනනය කරයි; `loopback_v4(port)` පරීක්ෂණ සහ ලූප් මූලාශ්‍ර සඳහා `127.0.0.1` IPv4 ලූප් ලින්ක් ලිපිනයක් ගොඩනඟයි; `from_socket_addr` / `from_tcp_addr` `SocketAddr` වෙතින් ගොඩනඟයි; `to_socket_addr` UDP/TCP ලිපින සඳහා පමණක් ප්‍රතිඵලයක් ආපසු දෙයි; `is_v4_mapped` IPv4 මැපින් පෙරහුරුවක් ඇති බව තීරණය කරයි.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ලිපිනයක් ගෝලීයව මාර්ගගත කළ හැකිදැයි තීරණය කරයි; පෞද්ගලික ජාල කොටස්, CGNAT, Fake-IP, ලූප්, ලින්ක්-ස්ථානීය සහ ලේඛන ලිපින බැහැර කරයි; `mpath-pubip` සහ `mpath-doh` මෙම තීරණ ක්‍රමයම යළි භාවිත කරයි.

`LinkMeta` යනු බැඳීමෙන් පසු වෙනස් නොවන විස්තරයකි: ලින්ක් අංකය `id`, වර්ගය `kind`, හැකියාවන් `caps`, එක් පැකට් සඳහා උපරිමය `mtu`, GSO උපරිම කොටස් සංඛ්‍යාව `gso_max_seg` සහ ස්ථානීය ලිපිනය `local`.

### විකල්ප IP කේතනය/විකේතනය

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` බයට් 1ක පරිවාර සලකුණක් (`0` / `4` / `6`) + බයට් 4/16ක ලිපින කේතනයක් භාවිතයෙන් විකල්ප IPv4/IPv6 අන්ත ලිපින කේතනය කරයි; මෙය `bbb` සහ `msync` හි පාලන-පැති සන්දේශ යළි භාවිත කිරීම සඳහා ය.

### `LinkKind` සහ `LinkCaps`

`LinkKind` හි `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` සහ `Custom` ඇතුළත් වේ; `is_udp` / `is_tcp` / `is_socket` ශාඛාකරණය සඳහා භාවිත කෙරේ.

`LinkCaps` යනු `u16` හැකියා බිටු වේ:

- `BATCH_SEND` / `BATCH_RECV`: බැච් ප්‍රේෂණය/ග්‍රහණය.
- `GSO` / `GRO`: ප්‍රේෂණ කොටස්කරණ අවමත්කරණය සහ ග්‍රහණ එකතු කිරීම.
- `ECN`: ECN සලකුණු කියවා ලිවිය හැකිය.
- `IPV6`: IPv6 ලින්ක්.
- `LOCAL_ONLY`: ස්ථානීයව පමණක් භාවිත කළ හැකිය.
- `RELIABLE_STREAM`: විශ්වාසදායක, ක්‍රමානුකූල ප්‍රවාහ වාහකයක්; පැකට් මට්ටමේ ප්‍රතිප්‍රේෂණය සහ ඝනත්ව පාලනය නොගනී.
- `MULTIPLEX_RELAY`: රිලේ බහු-භාවිත ෆ්‍රේම් ආකෘතිය.
- `MAY_FRAGMENT`: කොටස් නොකිරීම සහතික කළ නොහැක; ඉහළ MTU සෝදිසි බැලීම නොගනී.

### `RxMeta`

ග්‍රහණය සම්පූර්ණ වූ විට මෙටා දත්ත: `len` වලංගු බයට් සංඛ්‍යාව, `src` ප්‍රතිපක්ෂ ලිපිනය, `gso_seg` එකතු කළ කොටස් සංඛ්‍යාව, `ecn` ECN බිටු, `head` අස්‍රීය දත්තවල ආරම්භක විස්ථාපනය සහ `buf_idx` ස්ලොට් දර්ශකය. `plain` අවමත්කරණ දත්ත නොමැති පෙරනිමි අගයක් ගොඩනඟයි.

### `AsyncLink` සහ `OwnedBuf`

`OwnedBuf` යනු පුල් කළ බෆරයක හිමිකම් අමූර්තනයකි: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ක්ෂමතාව අඩු නම් `false` ආපසු දෙයි), `truncate`, `capacity`, සහ විකල්ප `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` මෙම ලක්ෂණය ක්‍රියාන්විත කර ඇත.

`AsyncLink<B: OwnedBuf>` රන්ටයිම් සමඟ බැඳී නොසිටින අතර, ආපසු දෙන future එකට `Send` සීමාවක් නැත:

- `meta`: `&LinkMeta` ආපසු දෙයි.
- `send_to(dst, buf)` / `recv_from(buf)`: ප්‍රේෂණය/ග්‍රහණයෙන් පසු බෆරය ආපසු දෙයි; `(ප්‍රතිඵලය, buf)` ආපසු දෙයි.
- `recv_meta_from(buf)`: `RxMeta` සමඟ ආපසු දෙයි; `recv_meta_bytes` සෘජුවම `BytesMut` වෙත ග්‍රහණය කරයි; සහාය නොදක්වන පසුබිම් `Unsupported` ආපසු දෙයි.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: අවහිර නොවන වේග මාර්ග; `None` යනු `WouldBlock` හෝ සහාය නොමැති බව පෙන්වයි.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: හෙඩර් සඳහා අවකාශය වෙන් කිරීම, ස්ථානයේම ඇසුරු කිරීම සහ පෙර සූදානම් කළ බෆරයක් ප්‍රේෂණය කිරීම.
