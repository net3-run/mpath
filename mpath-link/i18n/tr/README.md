# Çalışma Zamanı Veri Bildirimi Olmayan Bağlantı

İletim katmanı için soket uygulamasından ayrıştırılmış bir bağlantı modeli tanımlanır: `LinkAddr` / `LinkMeta` adres, MTU ve yetenekleri; `AsyncLink` / `OwnedBuf` ise sahipliğin iade edildiği asenkron gönderme/alma işlemlerini tanımlar.

Çok yollu motor, bağlantı seçimini `LinkAddr` üzerinden yapar; toplu işleme, GSO, ECN ve MTU keşfini `LinkCaps` temelinde belirler. Alt katmanın UDP, TCP, röle ya da bellek döngüsü olup bilmesine gerek yoktur.

Çizgi formatı [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) tarafından uygulanır; asenkron sürücü [hio](https://atomgit.com/net3/hio) ile entegre edilebilir.

## Kullanım ve Arayüz

```rust
//! `LinkAddr` ve `LinkMeta` yapılarının oluşturulup ileri-geri kodlanmasını gösterir.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Kodlama sonrası aynı tampondan çözüldüğünde adres tamamen geri yüklenmelidir
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Bağlantı bağlanırken statik meta bilgiler tek seferde doldurulur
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

### `LinkAddr` ve `LinkMeta`

`LinkAddr`, çeşitli bağlantı adreslerini tek tip bir düzenle ifade eder: `kind`, `port_hint`, 16 baytlık `ip` (IPv4 için `::ffff:a.b.c.d` olarak saklanır) ve `scope_id`; sabit uzunluklu kodlaması `ADDR_WIRE_LEN` bayttır.

`unspec(kind)` bir yer tutucu adres oluşturur; `loopback_v4(port)` test ve döngü referansları için `127.0.0.1` IPv4 döngü bağlantı adresini oluşturur; `from_socket_addr` / `from_tcp_addr` bir `SocketAddr`'den adres oluşturur; `to_socket_addr` yalnızca UDP/TCP adresleri için sonuç döndürür; `is_v4_mapped` IPv4 eşleme önekini tespit eder.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` adresin küresel olarak yönlendirilebilir olup olmadığını belirler; özel ağ aralıklarını, CGNAT, Fake-IP, döngü, bağlantı-yerel ve dokümantasyon adreslerini hariç tutar. `mpath-pubip` ve `mpath-doh` bu denetim setini yeniden kullanır.

`LinkMeta`, bağlandıktan sonra değişmeyen bir tanımlamadır: bağlantı kimliği `id`, türü `kind`, yetenekleri `caps`, tek paket üst sınırı `mtu`, GSO maksimum segment sayısı `gso_max_seg` ve yerel adresi `local`.

### İsteğe Bağlı IP Kodlama/Çözme

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)`, isteğe bağlı IPv4/IPv6 uç noktalarını 1 baytlık aile etiketi (`0` / `4` / `6`) + 4/16 baytlık adres kodlamasıyla kodlar; `bbb` ve `msync` kontrol düzlemi mesajları tarafından yeniden kullanılır.

### `LinkKind` ve `LinkCaps`

`LinkKind`, `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ve `Custom` türlerini kapsar; `is_udp` / `is_tcp` / `is_socket` dallanma için kullanılır.

`LinkCaps` bir `u16` yetenek biti setidir:

- `BATCH_SEND` / `BATCH_RECV`: Toplu gönderme ve alma.
- `GSO` / `GRO`: Gönderme segmentasyon offload'ı ve alma birleştirme.
- `ECN`: ECN işaretçilerinin okunup yazılabilmesi.
- `IPV6`: IPv6 bağlantısı.
- `LOCAL_ONLY`: Yalnızca yerel olarak kullanılabilir.
- `RELIABLE_STREAM`: Güvenilir ve sıralı akış taşıyıcısı; paket düzeyinde yeniden iletim ve tıkanıklık kontrolü atlanır.
- `MULTIPLEX_RELAY`: Röle çoklama çerçeve formatı.
- `MAY_FRAGMENT`: Parçalanmama garantisi verilemez; yukarı yönlü MTU keşfi atlanır.

### `RxMeta`

Alma tamamlandığında meta bilgileri: `len` geçerli bayt sayısı, `src` karşı taraf adresi, `gso_seg` birleştirilmiş segment sayısı, `ecn` ECN biti, `head` düz metin başlangıç ofseti ve `buf_idx` yuva indeksi. `plain`, offload bilgisi olmayan varsayılan değeri oluşturur.

### `AsyncLink` ve `OwnedBuf`

`OwnedBuf`, havuzlanmış tamponların sahiplik soyutlamasıdır: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (yetersiz kapasitede `false` döndürür), `truncate`, `capacity` ile isteğe bağlı `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` yöntemlerini sunar. `Vec<u8>` bu trait'i zaten uygular.

`AsyncLink<B: OwnedBuf>` çalışma zamanına bağlı değildir; döndürülen future `Send` kısıtlaması taşımaz:

- `meta`: `&LinkMeta` döndürür.
- `send_to(dst, buf)` / `recv_from(buf)`: Gönderme/alma sonrası tamponu iade eder, `(sonuç, buf)` döndürür.
- `recv_meta_from(buf)`: `RxMeta` ile birlikte alır; `recv_meta_bytes` doğrudan `BytesMut` içine alır, desteklenmeyen arka uçlar `Unsupported` döndürür.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: Engellemeyen hızlı yol; `None` değeri `WouldBlock` veya desteklenmediği anlamına gelir.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: Başlık için yer ayırma, yerinde paketleme ve önceden hazırlanmış tamponu gönderme.
