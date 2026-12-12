# Nasc Seolta Gan Rith-ama

Sainmhún nasc don hionad iompraithe, dítharrthaithe ó chur chun feidhme suicéid: aithíonn `LinkAddr` / `LinkMeta` seolta, MHTU agus cumasacha; aithíonn `AsyncLink` / `OwnedBuf` seoladh/gabháil asinchronach ar bhealach seachadta úinéireachta.

Roghnaíonn innil iolbhealach nasc de réir `LinkAddr` agus cinneann sé próiseáil bhaití, GSO, ECN agus anailísiú MHTU de réir `LinkCaps`, gan gá a bheith agat eolas an mbeadh an t-ionscáil fholach faoi thuaidh UDP, TCP, rialú nó luábh in-ámhna.

Tá formáid na sreá curtha chun feidhme ag [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); is féidir draifigh asinchronacha a cheangal le [hio](https://atomgit.com/net3/hio).

## Úsáid agus Comhéagair

```rust
//! Taispeánan ag togáil agus ag códáil/adchódáil fhillte `LinkAddr` agus `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Tar éis códaithe, adchódáil ón mbufair chéanna; ba cheart gurb ionann an seoladh go hiomlán
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Nuair nasc a bhreithniú, líon na meiteashonraí statacha in aon bhabhta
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

### `LinkAddr` agus `LinkMeta`

Úsáideann `LinkAddr` leagan aontaithe chun seolta nasc éagsúla a léiriú: `kind`, `port_hint`, `ip` 16 bheitéar (IPv4 á stóráil mar `::ffff:a.b.c.d`) agus `scope_id`, codáil fhad shocrais do `ADDR_WIRE_LEN` bheitéar.

Gineann `unspec(kind)` seoladh áite; tógann `loopback_v4(port)` seoladh luábh IPv4 do `127.0.0.1`, le húsáid in tástáil agus i mbunlíonra luábh; tógann `from_socket_addr` / `from_tcp_addr` ó `SocketAddr`; níl `to_socket_addr` ag fillichí ach seolta UDP/TCP; cinneann `is_v4_mapped` réamhfhhoghar IPv4 máipithe.

Cinneann `is_public_ipv4` / `is_public_ipv6` / `is_public_ip` an bhfuil seoladh eagrúla ar an saol, ag eascairte seicinn príobháideacha, CGNAT, Fake-IP, luábh, seolta nasctha áitiúla agus seolta doiciméide; aonachraíonn `mpath-pubip` agus `mpath-doh` na tuairimí seo.

Is cur síos é `LinkMeta` nach n-athraíonn i ndiaidh breithnithe: uimhir nasc `id`, cineál `kind`, cumais `caps`, teorainn aon phacáide `mtu`, líon seanscairthe GSO is mó `gso_max_seg` agus seoladh áitiúil `local`.

### Códaíocht / Adchódáil Roghnach IP

Úsáideann `encode_opt_ip(ip, w)` / `decode_opt_ip(r)` comhartha teaghlach 1 bheitéar (`0` / `4` / `6`) + seoladh 4/16 bheitéar chun críochphointí IPv4/IPv6 roghnacha a chódú, le húsáid aghaidh rialaithe `bbb` agus `msync`.

### `LinkKind` agus `LinkCaps`

Cuimsíonn `LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` agus `Custom`; úsáidtear `is_udp` / `is_tcp` / `is_socket` le haghaidh eangálacha.

Is biti cumais `u16` iad `LinkCaps`:

- `BATCH_SEND` / `BATCH_RECV`: seoladh/gabháil ar bhonn bailithe.
- `GSO` / `GRO`: díghoiriú seanscairthe seolta agus grúpáil ghabhála.
- `ECN`: comharthaí ECN inléite/inscríbthe.
- `IPV6`: nasc IPv6.
- `LOCAL_ONLY`: ar an gcoileán seo amháin.
- `RELIABLE_STREAM`: iolán sreafa iontaosta ordaithe, ag trasnú athsheoladh leibhéal an phacáid agus rialú teatáin.
- `MULTIPLEX_RELAY`: formáid fráma iolraithe rialaithe.
- `MAY_FRAGMENT`: ní féidir ráthaú nach bhfuil frithscannadh ann; trasnaíonn sé anailísiú MHTU in aghaidh an tslí.

### `RxMeta`

Meiteashonraí críochnaithe ghabhála: `len` líon na mbuíonn bailí, `src` seoladh an cheann eile, `gso_seg` líon seanscairthe grúpáilte, `ecn` bití ECN, `head` aisleaganú tosaigh an phláintéacsa agus `buf_idx` innéacs an tslóige. Tógann `plain` luach réamhshocraithe gan eolas díghoiriúcháin.

### `AsyncLink` agus `OwnedBuf`

Is abstractaí úinéireachta é `OwnedBuf` do bhuafhuinnna poile: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (a fhilleann `false` nuair nach leor an comhac), `truncate`, `capacity`, in aghaidh `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` roghnacha. Tá an tréith seo curtha chun feidhme ag `Vec<u8>`.

Níl `AsyncLink<B: OwnedBuf>` ceangailte le rith-ama; níl srian `Send` ar an bhfoirtiú a fhilleann sé:

- `meta`: filleadh `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: i ndiaidh seoladh/gabháil, seachadta an bhufair ar ais, filleadh `(torthaí, buf)`.
- `recv_meta_from(buf)`: comhpháirte le `RxMeta`; ghabhann `recv_meta_bytes` díreach isteach i `BytesMut`; do bhuaile nachgcónnaí, filltear `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: bealach tapa neamh-chlochaithe; ciallaíonn `None` `WouldBlock` nó nach bhfuil sé ar chead.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: ceann ceadaithe, incapsiú in-áit agus seoladh bufair réamhshuite.
