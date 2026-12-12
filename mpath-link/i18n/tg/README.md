# Занҷири дадатграммаи бе кордоди иҷрошавӣ

Таърифи моделҳои занҷир барои қабати интиқол, ки аз татбиқи сокет ҷудосозӣ шудааст: `LinkAddr` / `LinkMeta` суроға, MTU ва қобилиятҳоро тавсиф мекунанд, `AsyncLink` / `OwnedBuf` фиристодан ва қабули асинхронии баргардонандаи молкиятро тавсиф мекунанд.

Муҳаррики роҳи бисёр бо `LinkAddr` занҷирро интихоб мекунад, бо `LinkCaps` коркарди партиявӣ, GSO, ECN ва ҷустуҷӯи MTU-ро муайян мекунад, ва ҳоҷияти донистани ин ки зерпоя UDP, TCP, релей ё ҳалқаи хотира аст, нест.

Шакли хатро [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) амалӣ мегардонад; ҳайдаткунандаи асинхронӣ метавонад бо [hio](https://atomgit.com/net3/hio) пайваст шавад.

## Истифода ва интерфейс

```rust
//! Намоиши сохтан ва кодбарорӣ/кодшудани `LinkAddr` ва `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Кодшудан аз ҳамон буфер пас аз кодбарорӣ, суроға бояд пурра барқарор шавад
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Вақти пайваст кардани занҷир, маълумоти иловагии статикиро якбора пур кардан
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

### `LinkAddr` ва `LinkMeta`

`LinkAddr` бо тарҳи ягона суроғаҳои гунави занҷирро ифода мекунад: `kind`, `port_hint`, 16 байт `ip` (IPv4 ҳамчун `::ffff:a.b.c.d` нигоҳ дошта мешавад) ва `scope_id`, кодшуда бо дарозии доимӣ `ADDR_WIRE_LEN` байт.

`unspec(kind)` суроғаи ҷойиваз месозад; `loopback_v4(port)` суроғаи занҷири ҳалқаи IPv4-и `127.0.0.1` месозад, ки барои санҷиш ва меъёри ҳалқа истифода мешавад; `from_socket_addr` / `from_tcp_addr` аз `SocketAddr` месозад; `to_socket_addr` танҳо барои суроғаҳои UDP/TCP натиҷа бармеорад; `is_v4_mapped` пешнавиши нигоршудаи IPv4-ро муайян мекунад.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` муайян мекунанд, ки оё суроға рамзеркунандаи ҷаҳонӣ аст, сегментҳои шахсӣ, CGNAT, Fake-IP, ҳалқа, бахши занҷирӣ ва суроғаҳои ҳуҷҷатиро истисно мекунад; `mpath-pubip` ва `mpath-doh` ин тафтишро такрор истифода мекунанд.

`LinkMeta` тавсифи пас аз пайвастшавӣ тағйирнопазир аст: рақами занҷир `id`, навъ `kind`, қобилиятҳо `caps`, ҳадди актари як баста `mtu`, шумораи аксари қисмҳои GSO `gso_max_seg` ва суроғаи маҳаллӣ `local`.

### Кодбарорӣ ва кодшудани ихтиёрии IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` бо 1 байт нишонаи оила (`0` / `4` / `6`) + 4/16 байт суроға, нуқтаҳои интиҳои ихтиёрии IPv4/IPv6-ро код мекунанд, барои паёмҳои қабати идоракунии `bbb` ва `msync` такрор истифода мешавад.

### `LinkKind` ва `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ва `Custom`-ро фаро мегирад; `is_udp` / `is_tcp` / `is_socket` барои шохабар истифода мешавад.

`LinkCaps` битҳои қобилияти `u16` аст:

- `BATCH_SEND` / `BATCH_RECV`: фиристодан ва қабули партиявӣ.
- `GSO` / `GRO`: оффлоди тақсимоти фиристодан ва ҷамъбасти қабул.
- `ECN`: хондан ва нависдани нишонаҳои ECN имкон дорад.
- `IPV6`: занҷири IPv6.
- `LOCAL_ONLY`: танҳо барои ин компютер истифода мешавад.
- `RELIABLE_STREAM`: боргузарониши ҷараёни беҳамон ва бо тартиб, такрори дар сатҳи баста ва идоракунии пуршавиро меҳрузад.
- `MULTIPLEX_RELAY`: шакли фарми такрорӣ барои релей.
- `MAY_FRAGMENT`: кафолати набудани тақсимот нест, ҷустуҷӯи MTU ба боло меҳрузад.

### `RxMeta`

Маълумоти иловагии анҷоми қабул: `len` шумораи байтҳои солим, `src` суроғаи тарафи дигар, `gso_seg` шумораи қисмҳои ҷамъбастшуда, `ecn` битҳои ECN, `head` офсери оғози матни ошкоро ва `buf_idx` индекси ҷойгоҳи буфер. `plain` қимати пешфарзро бе маълумоти оффлод месозад.

### `AsyncLink` ва `OwnedBuf`

`OwnedBuf` абстрактсияи молкӣ барои буфери пулӣ аст: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ҳаҷм нокифоя `false` бармегардонад), `truncate`, `capacity`, ва ихтиёрӣ `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ин трейтро амалӣ кардааст.

`AsyncLink<B: OwnedBuf>` ба иҷрошавӣ пайваст намешавад, future-и баргашта бе маҳдудияти `Send` аст:

- `meta`: `&LinkMeta`-ро бармегардонад.
- `send_to(dst, buf)` / `recv_from(buf)`: пас аз фиристодан/қабул буферро бармегардонад, `(натиҷа, buf)`-ро бармегардонад.
- `recv_meta_from(buf)`: бо `RxMeta`; `recv_meta_bytes` мустақиман ба `BytesMut` қабул мекунад, бекҳои дастгирӣ нашуда `Unsupported` бармегардонанд.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: роҳи тези ғайриблокушаванда, `None` `WouldBlock` ё дастгирӣ нашударо ифода мекунад.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: ҷойгиркунии сардара, бастан дар ҷо ва фиристодани буфери тайёршуда.
