# Çalışma zamanı olmayan məlumat paketi kanalı

Ötürmə qatı üçün soket həyata keçirməsindən ayrışdırılmış kanal modeli müəyyən olunur: `LinkAddr` / `LinkMeta` ünvan, MTU və imkanları təsvir edir; `AsyncLink` / `OwnedBuf` isə mülkiyyətin qaytarılması əsasında asinxron göndərmə-qəbulu təsvir edir.

Çoxyollu mühərrik kanalı `LinkAddr` əsasında seçir, `LinkCaps` əsasında isə partiyalı emal, GSO, ECN və MTU aşkarlamasını müəyyən edir; alt qatın UDP, TCP, relaysi və ya yaddaş döngəsi olmasını bilməsinə ehtiyac yoxdur.

Xətt formatı [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) tərəfindən həyata keçirilir; asinxron sürücü [hio](https://atomgit.com/net3/hio) ilə əlaqələndirilə bilər.

## İstifadə və interfeys

```rust
//! `LinkAddr` və `LinkMeta` obyektlərinin yaradılması və kodlaşdırma-dekodlaşdırma dövrü nümunəsi.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Kodlaşdırmadan sonra eyni buferdən dekodlaşdırıldıqda ünvan tam bərpa edilməlidir
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Kanala bağlanarkən statik meta məlumatlar bir dəfə daxil edilir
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

### `LinkAddr` və `LinkMeta`

`LinkAddr` müxtəlif kanal ünvanlarını vahid düzülüşlə ifadə edir: `kind`, `port_hint`, 16 baytlıq `ip` (IPv4 `::ffff:a.b.c.d` şəklində saxlanılır) və `scope_id`; sabit uzunluqlu kodlaşdırma `ADDR_WIRE_LEN` baytdır.

`unspec(kind)` yer tutan ünvan yaradır; `loopback_v4(port)` sınaq və döngə etalonları üçün `127.0.0.1` IPv4 döngə kanal ünvanı qurur; `from_socket_addr` / `from_tcp_addr` `SocketAddr`-dən qurur; `to_socket_addr` yalnız UDP/TCP ünvanları üçün nəticə qaytarır; `is_v4_mapped` IPv4 mapping prefiksini yoxlayır.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ünvanın qlobal marşrutlaşdırıla bilən olub-olmadığını yoxlayır; xüsusi şəbəkə seqmentlərini, CGNAT, Fake-IP, döngə, kanal-daxili və sənəd ünvanlarını istisna edir; `mpath-pubip` və `mpath-doh` bu yoxlama dəstinə istifadə edir.

`LinkMeta` bağlandıqdan sonra dəyişməyən təsvirdir: kanal nömrəsi `id`, növü `kind`, imkanları `caps`, tək paketin maksimum ölçüsü `mtu`, GSO-nun maksimum seqment sayı `gso_max_seg` və yerli ünvan `local`.

### İsteğe bağlı IP kodlaşdırma/dekodlaşdırma

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 baytlıq ailə işarəsi (`0` / `4` / `6`) + 4/16 baytlıq ünvan kodlaşdırması ilə isteğe bağlı IPv4/IPv6 uclarını kodlaşdırır; `bbb` və `msync`-in idarəetmə səthi mesajlarında istifadə olunur.

### `LinkKind` və `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` və `Custom` növlərini əhatə edir; `is_udp` / `is_tcp` / `is_socket` budaqlanma üçün istifadə olunur.

`LinkCaps` `u16` tipli imkan bitləridir:

- `BATCH_SEND` / `BATCH_RECV`: partiyalı göndərmə və qəbul.
- `GSO` / `GRO`: göndərmə seqmentləşdirməsinin yükü azaldılması və qəbul birləşdirməsi.
- `ECN`: ECN nişanlarının oxunması və yazılması.
- `IPV6`: IPv6 kanalı.
- `LOCAL_ONLY`: yalnız yerli mühitdə mötəridir.
- `RELIABLE_STREAM`: etibarlı və ardıcıllıqlı axın daşıyıcısı; paket səviyyəli təkrar göndərmə və sıxışma idarəetməsi keçirilir.
- `MULTIPLEX_RELAY`: relaysdə çoxlamlı çərçivə formatı.
- `MAY_FRAGMENT`: parçalanmamağa zəmanət verilmir; yuxarı MTU aşkarlaması keçirilir.

### `RxMeta`

Qəbul tamamlandıqda meta məlumatlar: `len` — etibarlı bayt sayı, `src` — qarşı tərəfin ünvanı, `gso_seg` — birləşdirilmiş seqmentlərin sayı, `ecn` — ECN bitləri, `head` — açıq mətnin başlanğıc ofseti və `buf_idx` — yuva indeksi. `plain` yükləməsiz məlumatlar üçün standart dəyəri yaradır.

### `AsyncLink` və `OwnedBuf`

`OwnedBuf` bufer havuzunun mülkiyyət abstraksiyasıdır: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (yetərli tutum olmadıqda `false` qaytarır), `truncate`, `capacity` və isteğe bağlı `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` metodları. `Vec<u8>` bu xüsusiyyəti artıq həyata keçirir.

`AsyncLink<B: OwnedBuf>` çalışma zamanına bağlanmır; qaytarılan future `Send` məhdudiyyətinə malik deyil:

- `meta`: `&LinkMeta` qaytarır.
- `send_to(dst, buf)` / `recv_from(buf)`: göndərmə/qəbudən sonra buferi qaytarır, `(nəticə, buf)` qaytarır.
- `recv_meta_from(buf)`: `RxMeta` ilə birlikdə qəbul edir; `recv_meta_bytes` məlumatı birbaşa `BytesMut`-a qəbul edir, dəstəklənməyən backend `Unsupported` qaytarır.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: qeyri-bloklayan sürətli yol; `None` — `WouldBlock` və ya dəstəklənməməni bildirir.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: başlıq üçün yer ayırma, yerində qablaşdırma və hazır buferin göndərilməsi.
