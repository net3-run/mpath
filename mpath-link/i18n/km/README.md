# គ្មានខ្សែទំនាក់ទំនងដែលមានទិន្នន័យពេលប្រតិបត្តិករ

កំណត់គំរូខ្សែទំនាក់ទំនងដែលបំបែកការអនុវត្តសូកេតចេញពីស្រទាប់ដឹកជញ្ជូន៖ `LinkAddr` / `LinkMeta` ពិពណ៌នាអំពីអាសយដ្ឋាន, MTU និងសមត្ថភាព រីឯ `AsyncLink` / `OwnedBuf` ពិពណ៌នាអំពីការផ្ញើ-ទទួលអស៊ីនគ្រោងតាមរបៀបដែលប្រគល់កម្មសិទ្ធិវិញ។

ម៉ាស៊ីនខ្សែច្រើនជ្រើសខ្សែទំនាក់ទំនងតាម `LinkAddr` និងកំណត់ការដំណើរការជាក្រុម, GSO, ECN និងការរុករក MTU តាម `LinkCaps` ដោយមិនចាំបាច់ដឹងថាស្រទាប់ក្រោមគឺ UDP, TCP, រ៉េឡេ ឬវិលវិញក្នុងអង្គចងចាំឡើយ។

ទម្រង់ខ្សែត្រូវបានអនុវត្តដោយ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)；ឌ្រាយវើអស៊ីនគ្រោងអាចតភ្ជាប់ទៅ [hio](https://atomgit.com/net3/hio)។

## ការប្រើប្រាស់ និងអ៊ីនធឺហ្វេស

```rust
//! បង្ហាញការបង្កើត និងការកូដ-ដេកូដទៅមកនៃ `LinkAddr` និង `LinkMeta`។

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // បន្ទាប់ពីកូដ ត្រូវដេកូដពីប៊ូហ្វើរដដែល ហើយអាសយដ្ឋានគួរត្រូវបានស្តារឡើងវិញទាំងស្រុង
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // ពេលភ្ជាប់ខ្សែ ត្រូវបំពេញព័ត៌មានមេតាថេរម្តងតែមួយ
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

### `LinkAddr` និង `LinkMeta`

`LinkAddr` ប្រើរចនាសម្ព័ន្ធតែមួយគត់ដើម្បីតំណាងអាសយដ្ឋានខ្សែទំនាក់ទំនងផ្សេងៗ៖ `kind`, `port_hint`, `ip` ទំហំ 16 អក្សរ (IPv4 ត្រូវបានរក្សាទុកជា `::ffff:a.b.c.d`) និង `scope_id` ដែលកូដជាទំហំថេរ `ADDR_WIRE_LEN` អូក្តេត។

`unspec(kind)` បង្កើតអាសយដ្ឋានកន្លែងទុក; `loopback_v4(port)` បង្កើតអាសយដ្ឋានខ្សែវិលវិញ IPv4 `127.0.0.1` សម្រាប់ការធ្វើតេស្ត និងការវាស់ស្តង់ដារវិលវិញ; `from_socket_addr` / `from_tcp_addr` បង្កើតពី `SocketAddr`; `to_socket_addr` ត្រឹមតែប្រគល់លទ្ធផលសម្រាប់អាសយដ្ឋាន UDP/TCP; `is_v4_mapped` ពិនិត្យថាតើមានប្រូហ្វីល IPv4 ម៉ាបឬអត់។

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ពិនិត្យថាតើអាសយដ្ឋានអាចរ៉ាវ៉ាត់បានទូទាំងពិភពលោកឬអត់ ដោយលើកលែងបណ្តាញឯកជន, CGNAT, Fake-IP, វិលវិញ, ខ្សែក្នុងតំបន់ និងអាសយដ្ឋានឯកសារ; `mpath-pubip` និង `mpath-doh` ប្រើប្រាស់ការពិនិត្យនេះដូចគ្នា។

`LinkMeta` គឺជាពិពណ៌នាដែលមិនផ្លាស់ប្តូរទៀតក្រោយភ្ជាប់៖ លេខសម្គាល់ខ្សែ `id`, ប្រភេទ `kind`, សមត្ថភាព `caps`, ទំហំអតិបរមាមួយកញ្ចប់ `mtu`, ចំនួនសេក្ទុងអតិបរមាសម្រាប់ GSO `gso_max_seg` និងអាសយដ្ឋានក្នុងស្រុក `local`។

### កូដ-ដេកូដ IP ជម្រើស

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` ប្រើស្លាកប្រភេទ 1 អូក្តេត (`0` / `4` / `6`) បូកនឹងកូដអាសយដ្ឋាន 4/16 អូក្តេត ដើម្បីតំណាងចុងបញ្ចប់ IPv4/IPv6 ជម្រើស សម្រាប់ប្រើរួមនៅក្នុងសារផ្នែកគ្រប់គ្រងរបស់ `bbb` និង `msync`។

### `LinkKind` និង `LinkCaps`

`LinkKind` គ្របដណ្តប់ `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` និង `Custom`; `is_udp` / `is_tcp` / `is_socket` ប្រើសម្រាប់បំបែកផ្លូវ។

`LinkCaps` គឺជាប៊ីតសមត្ថភាព `u16`៖

- `BATCH_SEND` / `BATCH_RECV`៖ ការផ្ញើ-ទទួលជាក្រុម។
- `GSO` / `GRO`៖ ការបន្ធូរការបំបែកសេក្ទុងពេលផ្ញើ និងការរួមបញ្ចូលពេលទទួល។
- `ECN`៖ អាចអាន-សរសេរប៊ីត ECN។
- `IPV6`៖ ខ្សែ IPv6។
- `LOCAL_ONLY`៖ អាចប្រើបានតែក្នុងម៉ាស៊ីនប៉ុណ្ណោះ។
- `RELIABLE_STREAM`៖ មធ្យោបាយដឹកជញ្ជូនស្ទ្រីមដែលគួរឱ្យទុកចិត្ត និងមានលំដាប់ ដោយលុបចោលការផ្ញើឡើងវិញកម្រិតកញ្ចប់ និងការគ្រប់គ្រងការកកស្ទះ។
- `MULTIPLEX_RELAY`៖ ទម្រង់ស៊ុមរ៉េឡេដែលអាចបំបែកច្រើន។
- `MAY_FRAGMENT`៖ មិនអាចធានាថាមិនមានការបំបែកកញ្ចប់ ដូច្នេះលុបចោលការរុករក MTU ឡើងលើ។

### `RxMeta`

ព័ត៌មានមេតាបន្ទាប់ពីទទួលបាន៖ `len` ចំនួនអូក្តេតដែលមានសុពលភាព, `src` អាសយដ្ឋានខាងបញ្ជូន, `gso_seg` ចំនួនសេក្ទុងដែលរួមបញ្ចូល, `ecn` ប៊ីត ECN, `head` ចំណុចផ្លាស់ប្តូរចាប់ផ្តើមនៃអត្ថបទធម្មតា និង `buf_idx` ចំណុចសូត្រស្លត។ `plain` បង្កើតតម្លៃស្តង់ដារដែលគ្មានព័ត៌មានបន្ធូរ។

### `AsyncLink` និង `OwnedBuf`

`OwnedBuf` គឺជាអរូបីនៃកម្មសិទ្ធិលើប៊ូហ្វើរដែលត្រូវបានរៀបចំជាបណ្តាញ៖ `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ប្រគល់ `false` បើទំហំមិនគ្រប់), `truncate`, `capacity` ព្រមទាំង `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` ជាជម្រើស។ `Vec<u8>` បានអនុវត្តលក្ខណៈនេះរួចហើយ។

`AsyncLink<B: OwnedBuf>` មិនភ្ជាប់នឹងពេលប្រតិបត្តិករ ហើយ future ដែលប្រគល់មកមិនមានកំហិត `Send` ទេ៖

- `meta`៖ ប្រគល់ `&LinkMeta`។
- `send_to(dst, buf)` / `recv_from(buf)`៖ បន្ទាប់ពីផ្ញើ-ទទួល ត្រូវប្រគល់ប៊ូហ្វើរវិញ ហើយប្រគល់ `(លទ្ធផល, buf)`។
- `recv_meta_from(buf)`៖ ទទួលរួមជាមួយ `RxMeta`; `recv_meta_bytes` ទទួលផ្ទាល់ចូល `BytesMut` ហើយប្រព័ន្ធបញ្ចូលដែលមិនគាំទ្រនឹងប្រគល់ `Unsupported`។
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`៖ ផ្លូវលឿនមិនរង់ចាំ ដែល `None` មានន័យថា `WouldBlock` ឬមិនគាំទ្រ។
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`៖ កក់ទុកផ្នែកក្បាល, បិទបាំងនៅកន្លែង និងផ្ញើប៊ូហ្វើរដែលបានត្រៀមរួចជាស្រេច។
