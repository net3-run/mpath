# Առանց ռանթայմային տվյալների հաղորդագրությունների կապ

Փոխանցման շերտի համար սահմանվում է սոքեթի իրականացումից ապակապված կապի մոդելը․ `LinkAddr` / `LinkMeta` նկարագրում են հասցեն, MTU-ն և հնարավորությունները, `AsyncLink` / `OwnedBuf`՝ սեփականությունը վերադարձնող ոչ սինխրոն փոխանցումն ու ընդունումը։

Բազմուղի շարժիչը `LinkAddr`-ի համաձայն ընտրում է կապը, իսկ `LinkCaps`-ի համաձայն որոշում է խմբավորումը, GSO-ն, ECN-ը և MTU-ի հայտնաբերումը՝ առանց իմանալու, թե հիմքում UDP-ն է, TCP-ն, միջանկյալ կապը, թե հիշողության շրջանակային կապը։

Գծային ձևաչափն իրականացվում է [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ով․ ոչ սինխրոն դրայվերը կարող է կապվել [hio](https://atomgit.com/net3/hio)-ի հետ։

## Օգտագործում և ինտերֆեյսներ

```rust
//! Ցուցադրում է `LinkAddr`-ի և `LinkMeta`-ի կառուցումն ու երկկողմանի կոդավորում-վերծանումը։

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Կոդավորումից հետո նույն բուֆերից վերծանելիս հասցեն պետք է լիովին վերականգնվի
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Կապը կապելիս մեկ անգամ լրացվում են ստատիկ մետատվյալները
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

### `LinkAddr` և `LinkMeta`

`LinkAddr`-ը միասնական դասավորությամբ ներկայացնում է կապի տարբեր հասցեներ․ `kind`, `port_hint`, 16 բայթանոց `ip` (IPv4-ը պահվում է որպես `::ffff:a.b.c.d`) և `scope_id`․ հաստատուն երկարությամբ կոդավորումն ունի `ADDR_WIRE_LEN` բայթ։

`unspec(kind)`-ը ստեղծում է տեղապահ հասցե․ `loopback_v4(port)`-ը կառուցում է `127.0.0.1`-ի IPv4 շրջանակային կապի հասցեն՝ փորձարկումների և շրջանակային հենանիշների համար․ `from_socket_addr` / `from_tcp_addr`-ը կառուցում են այն `SocketAddr`-ից․ `to_socket_addr`-ը արդյունք է վերադարձնում միայն UDP/TCP հասցեների համար․ `is_v4_mapped`-ը ստուգում է IPv4 քարտեզման նախածանցը։

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip`-ը ստուգում են, թե արդյոք հասցեն համաշխարհային մակարդակով ուղղորդելի է՝ բացառելով մասնավոր ցանցային հատվածները, CGNAT-ը, Fake-IP-ը, շրջանակային, կապի տեղային և փաստաթղթային հասցեները․ `mpath-pubip`-ն ու `mpath-doh`-ն օգտագործում են այս ստուգումները։

`LinkMeta`-ը կապելուց հետո չփոփոխվող նկարագրություն է․ կապի համարը՝ `id`, տեսակը՝ `kind`, հնարավորությունները՝ `caps`, մեկ փաթեթի առավելագույնը՝ `mtu`, GSO-ի առավելագույն բաժինների թիվը՝ `gso_max_seg` և տեղային հասցեն՝ `local`։

### Ընտրովի IP կոդավորում-վերծանում

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)`-ը օգտագործում է 1 բայթանոց ընտանիքի նշում (`0` / `4` / `6`) և 4/16 բայթանոց հասցեի կոդավորում՝ ընտրովի IPv4/IPv6 կետեր ներկայացնելու համար․ դա օգտագործվում է `bbb`-ի և `msync`-ի կառավարման հարթության հաղորդագրություններում։

### `LinkKind` և `LinkCaps`

`LinkKind`-ը ընդգրկում է `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` և `Custom`․ `is_udp` / `is_tcp` / `is_socket`-ն օգտագործվում է ճյուղավորման համար։

`LinkCaps`-ը `u16` հնարավորությունների բիթերի դաշտ է․

- `BATCH_SEND` / `BATCH_RECV`․ խմբավորված փոխանցում և ընդունում։
- `GSO` / `GRO`․ փոխանցման բաժանման բեռի թեթևացում և ընդունման միաձուլում։
- `ECN`․ ECN նշումների կարդալու և գրելու հնարավորություն։
- `IPV6`․ IPv6 կապ։
- `LOCAL_ONLY`․ հասանելի է միայն տեղային մեքենայից։
- `RELIABLE_STREAM`․ հուսալի և կարգավորված հոսքի կրիչ՝ բացառելով փաթեթային վերաներկրումն ու խցանման կառավարումը։
- `MULTIPLEX_RELAY`․ միջանկյալ կապի բազմապատկված կադրերի ձևաչափ։
- `MAY_FRAGMENT`․ չի կարելի երաշխավորել, որ կտորներ չեն լինի․ վերևի MTU-ի հայտնաբերումը բացառվում է։

### `RxMeta`

Ընդունման ավարտի մետատվյալներ․ `len`՝ արդյունավետ բայթերի քանակը, `src`՝ հակառակ կողմի հասցեն, `gso_seg`՝ միաձուլված բաժինների թիվը, `ecn`՝ ECN բիթը, `head`՝ բաց տեքստի սկզբնական շեղումը և `buf_idx`՝ բջջի ինդեքսը։ `plain`-ը ստեղծում է լռելյայն արժեք՝ առանց բեռի թեթևացման տվյալների։

### `AsyncLink` և `OwnedBuf`

`OwnedBuf`-ը պուլայնացված բուֆերի սեփականության աբստրակցիա է․ `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (եթե տարողությունը չի հերիքում՝ վերադարձնում է `false`), `truncate`, `capacity`, ինչպես նաև ընտրովի `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`։ `Vec<u8>`-ն արդեն իրականացնում է այս հատկանիշը։

`AsyncLink<B: OwnedBuf>`-ը ռանթայմային տվյալներին չի կապվում, իսկ վերադարձվող future-ը `Send` սահմանափակում չունի․

- `meta`․ վերադարձնում է `&LinkMeta`։
- `send_to(dst, buf)` / `recv_from(buf)`․ փոխանցումից կամ ընդունումից հետո բուֆերը վերադարձվում է, վերադարձվում է `(արդյունք, buf)`։
- `recv_meta_from(buf)`․ հետևում է `RxMeta`-ը․ `recv_meta_bytes`-ն ուղղակիորեն ընդունում է `BytesMut`-ի մեջ, իսկ չաջակցող հետնամասերը վերադարձնում են `Unsupported`։
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`․ ոչ պարգևատրող արագ ուղիներ․ `None`-ը նշանակում է `WouldBlock` կամ չաջակցություն։
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`․ գլխավոր մասի համար պահեստավորում, տեղում փաթեթավորում և արդեն պատրաստ բուֆերի փոխանցում։
