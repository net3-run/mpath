# მონაცემთა გრამის ლინკი (რაუნტტაიმის გარეშე)

ტრანსპორტული ფენისთვის სოკეტის იმპლემენტაციისგან დეკუპირებული ლინკის მოდელის განსაზღვრა: `LinkAddr` / `LinkMeta` აღწერს მისამართს, MTU-სა და უნარებს, ხოლო `AsyncLink` / `OwnedBuf` – მფლობელობის დაბრუნებაზე დაფუძნებულ ასინქრონულ გაგზავნა-მიღებას.

მრავალმარშრუტიანი ძრავი `LinkAddr`-ის მიხედვით აირჩევს ლინკს, `LinkCaps`-ის მიხედვით კი განსაზღვრავს პარტიულ დამუშავებას, GSO-ს, ECN-სა და MTU-ის გამოკვლევას; არ სჭირდება ცოდნა იმისა, რომ ქვედა დონეზე UDP, TCP, რელაი თუ მეხსიერის loopback მდგომარეობაშია.

გადაცემის ფორმატი იქნა განხორციელებული [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ში; ასინქრონული დრაივერის შეერთება შესაძლებელია [hio](https://atomgit.com/net3/hio)-თან.

## გამოყენება და ინტერფეისი

```rust
//! `LinkAddr`-ისა და `LinkMeta`-ის კონსტრუქცია და წარმოთქმის/გადასავლელი კოდირ-დეკოდირების დემონსტრაცია.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // კოდირების შემდეგ იმავე ბუფერიდან დეკოდირებისას მისამართი სრულად აღდგება
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // ლინკის დაბმისას სტატიკური მეტაინფორმაცია ერთხელ შეივსება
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

### `LinkAddr` და `LinkMeta`

`LinkAddr` ეერთიანებული ლეიდაუტით წარმოადგენს სხვადასხვა ტიპის ლინკის მისამართს: `kind`, `port_hint`, 16 ბაიტის `ip` (IPv4 ინახება როგორც `::ffff:a.b.c.d`) და `scope_id`; ფიქსირებული სიგრძის კოდირება `ADDR_WIRE_LEN` ბაიტზე.

`unspec(kind)` ქმნის პარატიკულ მისამართს; `loopback_v4(port)` აგებს `127.0.0.1` IPv4 loopback ლინკის მისამართს ტესტისა და loopback ბენჩმარკისთვის; `from_socket_addr` / `from_tcp_addr` აგებს `SocketAddr`-დან; `to_socket_addr` მხოლოდ UDP/TCP მისამართებისთვის აბრუნებს შედეგს; `is_v4_mapped` ამუშავებს IPv4 mapping პრეფიქსს.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` განსაზღვრავს, არის თუ არა მისამართი გლობალურად მარშრუტიზებადი, გამორიცხავს private ქსელის სეგმენტებს, CGNAT-ს, Fake-IP-ს, loopback-ს, ლინკი-ლოკალურს და დოკუმენტაციის მისამართებს; `mpath-pubip` და `mpath-doh` ამ სისტემას ხელახლა გამოიყენებენ.

`LinkMeta` არის აღწერა, რომელიც დაბმის შემდეგ აღარ იცვლება: ლინკის ნომერი `id`, ტიპი `kind`, უნარები `caps`, ერთი პაკეტის მაქსიმალური ზომა `mtu`, GSO მაქსიმალური სეგმენტების რაოდენობა `gso_max_seg` და ლოკალური მისამართი `local`.

### არჩევითი IP კოდირ-დეკოდირება

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` ერთი ბაიტის ოჯახის მარკერით (`0` / `4` / `6`) + 4/16 ბაიტის მისამართით კოდირებს არჩევით IPv4/IPv6 ენდპოინტს, რასაც `bbb` და `msync` კონტროლის სიბაბის შეტყობინებლები ხელახლა გამოიყენებენ.

### `LinkKind` და `LinkCaps`

`LinkKind` მოიცავს `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` და `Custom`; `is_udp` / `is_tcp` / `is_socket` გამოიყენება განშტოებისთვის.

`LinkCaps` არის `u16` უნარების ბიტები:

- `BATCH_SEND` / `BATCH_RECV`: პარტიული გაგზავნა-მიღება.
- `GSO` / `GRO`: გაგზავნის სეგმენტაციის offload და მიღების აგრეგაცია.
- `ECN`: ECN მარკერის წაკითხვა და ჩაწერა.
- `IPV6`: IPv6 ლინკი.
- `LOCAL_ONLY`: მხოლოდ ლოკალური მანქანისთვის.
- `RELIABLE_STREAM`: დასაგუთხველი, დაწყობილი სტრიმის მატარებელი; გამოტოვებულია პაკეტის დონის გადაგზავნა და სიჭივის კონტროლი.
- `MULTIPLEX_RELAY`: რელაის მულტიპლექსირების ფარმის ფორმატი.
- `MAY_FRAGMENT`: დანაწილების გარეშე გარანტირება შეუძლებელია; გამოტოვებულია ზედა MTU გამოკვლევა.

### `RxMeta`

მიღების დასრულების მეტაინფორმაცია: `len` – ვალიდური ბაიტების რაოდენობა, `src` – მოპირდაპირე მისამართი, `gso_seg` – აგრეგირებული სეგმენტების რაოდენობა, `ecn` – ECN ბიტები, `head` – ციფრული ტექსტის საწყისი დაშორება, `buf_idx` – სლოტის ინდექსი. `plain` ქმნის offload ინფორმაციის გარეშე საწყის მნიერბუას.

### `AsyncLink` და `OwnedBuf`

`OwnedBuf` არის პულის ბუფერის მფლობელობის აბსტრაქცია: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (მავლადულობის ნაკლებობაზე `false`-ს აბრუნებს), `truncate`, `capacity`, და არჩევითი `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>`-მა ამ trait-ის რეალიზაცია უკვე აქვს.

`AsyncLink<B: OwnedBuf>` რაუნტტაიმზე არ არის დაკავშირებული; დაბრუნებული future `Send` შეზღუდვას არ ატანს:

- `meta`: აბრუნებს `&LinkMeta`-ს.
- `send_to(dst, buf)` / `recv_from(buf)`: გაგზავნა-მიღების შემდეგ ბუფერი დაბრუნდება; აბრუნებს `(შედეგი, buf)`-ს.
- `recv_meta_from(buf)`: `RxMeta`-ს თან ახლავს; `recv_meta_bytes` პირდაპირ `BytesMut`-ში იღებს; მხარდაჭერის გარეშე ბექენდი `Unsupported`-ს აბრუნებს.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: არაბლოკინგი სწრაფი პარამეტრი; `None` ნიშნავს `WouldBlock`-ს ან მხარდაჭერის არარსებობას.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: თავისუფალი header-ის გამოყენება, ადგილზე ინკაფსულაცია და მზადყოფილი ბუფერის გაგზავნა.
