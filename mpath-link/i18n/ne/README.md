# रनटाइमविहीन डेटाग्राम लिंक

ट्रान्सपोर्ट तहका लागि सकेट कार्यान्वयनबाट अलग गरिएको लिंक मोडेल परिभाषित गरिन्छ: `LinkAddr` / `LinkMeta` ले ठेगाना, MTU र क्षमताहरू वर्णन गर्छन्, भने `AsyncLink` / `OwnedBuf` ले स्वामित्व फिर्ता गर्ने शैलीको असिंक्रोनस पठन-प्राप्ति वर्णन गर्छन्।

मल्टिपाथ इन्जिनले `LinkAddr` अनुसार लिंक छान्छ र `LinkCaps` अनुसार ब्याच प्रशोधन, GSO, ECN र MTU अन्वेषण तय गर्छ; तल्लो तह UDP, TCP, रिले वा इन-मेमोरी लूपब्याक के हो भन्ने थाहा पाउनु आवश्यक पर्दैन।

वायर ढाँचा [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ले कार्यान्वयन गर्छ; असिंक्रोनस ड्राइभरलाई [hio](https://atomgit.com/net3/hio) सँग जोड्न सकिन्छ।

## प्रयोग र इन्टरफेस

```rust
//! `LinkAddr` र `LinkMeta` निर्माण गरी दुवैतर्फ इन्कोडिङ-डिकोडिङ देखाइन्छ।

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // इन्कोड गरेपछि त्यही बफरबाट डिकोड गर्दा ठेगाना पूर्ण रूपमा पुनःस्थापित हुनुपर्छ
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // लिंक बाइन्ड गर्दा स्थिर मेटा-जानकारी एकैपटक भरिन्छ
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

### `LinkAddr` र `LinkMeta`

`LinkAddr` ले विविध लिंक ठेगानालाई एउटै लेआउटमा प्रस्तुत गर्छ: `kind`, `port_hint`, १६ बाइटको `ip` (IPv4 लाई `::ffff:a.b.c.d` का रूपमा भण्डारण गरिन्छ) र `scope_id`; यसको निश्चित-लम्बाइ इन्कोडिङ `ADDR_WIRE_LEN` बाइट हुन्छ।

`unspec(kind)` ले प्लेसहोल्डर ठेगाना बनाउँछ; `loopback_v4(port)` ले परीक्षण र लूपब्याक बेन्चमार्कका लागि `127.0.0.1` को IPv4 लूपब्याक लिंक ठेगाना बनाउँछ; `from_socket_addr` / `from_tcp_addr` ले `SocketAddr` बाट बनाउँछन्; `to_socket_addr` ले UDP/TCP ठेगानाका लागि मात्र परिणाम फर्काउँछ; `is_v4_mapped` ले IPv4 म्याप्ड प्रिफिक्स जाँच्छ।

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ले ठेगाना विश्वव्यापी रूपमा रुट गर्न योग्य छ कि छैन जाँच्छन्, र निजी नेटवर्क, CGNAT, Fake-IP, लूपब्याक, लिंक-लोकल तथा कागजात ठेगानालाई बाहिर राख्छन्; `mpath-pubip` र `mpath-doh` ले यही जाँच पुनः प्रयोग गर्छन्।

`LinkMeta` बाइन्ड भएपछि नबदलिने विवरण हो: लिंक नम्बर `id`, प्रकार `kind`, क्षमता `caps`, प्रति-प्याकेट अधिकतम `mtu`, GSO अधिकतम खण्ड संख्या `gso_max_seg` र स्थानीय ठेगाना `local`।

### वैकल्पिक IP इन्कोडिङ-डिकोडिङ

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` ले १ बाइटको परिवार चिन्ह (`0` / `4` / `6`) + ४/१६ बाइट ठेगाना प्रयोग गरी वैकल्पिक IPv4/IPv6 इन्डपोइन्ट इन्कोड गर्छ, जुन `bbb` र `msync` का कन्ट्रोल-प्लेन सन्देशहरूले पुनः प्रयोग गर्छन्।

### `LinkKind` र `LinkCaps`

`LinkKind` ले `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` र `Custom` समेट्छ; `is_udp` / `is_tcp` / `is_socket` शाखा निर्णयका लागि प्रयोग हुन्छन्।

`LinkCaps` एउटा `u16` क्षमता बिट हो:

- `BATCH_SEND` / `BATCH_RECV`: ब्याचमा पठन-प्राप्ति।
- `GSO` / `GRO`: पठाउँदा खण्डीकरण अफलोड र प्राप्त गर्दा समग्रीकरण।
- `ECN`: ECN चिन्ह पढ्न र लेख्न सकिन्छ।
- `IPV6`: IPv6 लिंक।
- `LOCAL_ONLY`: केवल स्थानीय मेसिनमा मात्र उपलब्ध।
- `RELIABLE_STREAM`: विश्वसनीय र क्रमबद्ध स्ट्रिम वाहक, प्याकेट-स्तरीय पुनःप्रेषण र कन्जेसन नियन्त्रण छोडिन्छ।
- `MULTIPLEX_RELAY`: रिले मल्टिप्लेक्स फ्रेम ढाँचा।
- `MAY_FRAGMENT`: नखण्डीकरणको ग्यारेन्टी छैन, माथिल्लो तहको MTU अन्वेषण छोडिन्छ।

### `RxMeta`

प्राप्ति सम्पन्न भएको मेटा-जानकारी: `len` प्रभावकारी बाइट संख्या, `src` प्रतिपक्षी ठेगाना, `gso_seg` समग्रीकृत खण्ड संख्या, `ecn` ECN बिट, `head` प्लेनटेक्स्ट सुरु हुने अफसेट र `buf_idx` स्लट इन्डेक्स। `plain` ले अफलोड जानकारी नभएको पूर्वनिर्धारित मान बनाउँछ।

### `AsyncLink` र `OwnedBuf`

`OwnedBuf` पुल गरिएका बफरको स्वामित्व एब्स्ट्र्याक्सन हो: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (क्षमता नपुगेमा `false` फर्काउँछ), `truncate`, `capacity`, साथै वैकल्पिक `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`। `Vec<u8>` ले यो विशेषता कार्यान्वयन गरिसकेको छ।

`AsyncLink<B: OwnedBuf>` रनटाइमसँग बाइन्ड हुँदैन, र यसले फर्काउने future मा `Send` बाध्यता हुँदैन:

- `meta`: `&LinkMeta` फर्काउँछ।
- `send_to(dst, buf)` / `recv_from(buf)`: पठन-प्राप्तिपछि बफर फिर्ता गर्छ, `(परिणाम, buf)` फर्काउँछ।
- `recv_meta_from(buf)`: `RxMeta` सहित; `recv_meta_bytes` ले सिधै `BytesMut` मा प्राप्त गर्छ, समर्थन नगर्ने ब्याकएन्डले `Unsupported` फर्काउँछ।
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: नन-ब्लकिङ द्रुत मार्ग, `None` ले `WouldBlock` वा असमर्थित जनाउँछ।
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: हेडर आरक्षण, स्थानमै एन्क्याप्सुलेसन र पहिल्यै तयार पारिएको बफर पठाउने।
