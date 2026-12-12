# बिना रनटाइम डेटाग्राम लिंक

ट्रांसपोर्ट लेयर के लिए सॉकेट कार्यान्वयन से अलग लिंक मॉडल परिभाषित करें: `LinkAddr` / `LinkMeta` पते, MTU और क्षमताओं का वर्णन करते हैं, `AsyncLink` / `OwnedBuf` स्वामित्व-वापसी-आधारित एसिंक्रोनस प्रेषण-प्राप्ति का वर्णन करते हैं।

मल्टीपाथ इंजन `LinkAddr` के आधार पर लिंक चुनता है और `LinkCaps` के आधार पर बैचिंग, GSO, ECN तथा MTU अन्वेषण तय करता है; उसे यह जानने की आवश्यकता नहीं कि नीचे की परत UDP, TCP, रिले या मेमोरी लूपबैक है।

वायर फ़ॉर्मैट का कार्यान्वयन [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) द्वारा किया गया है; एसिंक्रोनस ड्राइवर को [hio](https://atomgit.com/net3/hio) से जोड़ा जा सकता है।

## उपयोग और इंटरफ़ेस

```rust
//! `LinkAddr` और `LinkMeta` के निर्माण तथा द्विदिश एन्कोडिंग/डिकोडिंग का प्रदर्शन।

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // एन्कोडिंग के बाद उसी बफ़र से डिकोड करने पर पता पूरी तरह बहाल होना चाहिए
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // लिंक बाइंड करते समय एक ही बार में स्थिर मेटा-जानकारी भरें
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

### `LinkAddr` और `LinkMeta`

`LinkAddr` विभिन्न लिंक पतों को एक समान लेआउट में दर्शाता है: `kind`, `port_hint`, 16-बाइट `ip` (IPv4 को `::ffff:a.b.c.d` रूप में संग्रहीत) और `scope_id`; निश्चित-लंबाई एन्कोडिंग `ADDR_WIRE_LEN` बाइट्स की होती है।

`unspec(kind)` एक प्लेसहोल्डर पता उत्पन्न करता है; `loopback_v4(port)` परीक्षण एवं लूपबैक बेंचमार्क के लिए `127.0.0.1` का IPv4 लूपबैक लिंक पता बनाता है; `from_socket_addr` / `from_tcp_addr` `SocketAddr` से पता बनाते हैं; `to_socket_addr` केवल UDP/TCP पतों के लिए परिणाम लौटाता है; `is_v4_mapped` IPv4 मैप्ड प्रीफ़िक्स की जाँच करता है।

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` निर्धारित करते हैं कि पता वैश्विक रूप से रूटेबल है या नहीं—निजी नेटवर्क सेगमेंट, CGNAT, Fake-IP, लूपबैक, लिंक-लोकल और दस्तावेज़ीकरण पते अस्वीकृत हैं; `mpath-pubip` और `mpath-doh` इसी जाँच का पुन: उपयोग करते हैं।

`LinkMeta` बाइंडिंग के बाद अपरिवर्तनीय विवरण है: लिंक संख्या `id`, प्रकार `kind`, क्षमताएँ `caps`, प्रति-पैकेट अधिकतम सीमा `mtu`, GSO अधिकतम सेगमेंट संख्या `gso_max_seg` तथा स्थानीय पता `local`।

### वैकल्पिक IP एन्कोडिंग/डिकोडिंग

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1-बाइट फ़ैमिली मार्कर (`0` / `4` / `6`) + 4/16-बाइट पता के माध्यम से वैकल्पिक IPv4/IPv6 एंडपॉइंट को एन्कोड/डिकोड करते हैं, जिन्हें `bbb` और `msync` के कंट्रोल-प्लेन संदेशों में पुन: उपयोग किया जाता है।

### `LinkKind` और `LinkCaps`

`LinkKind` में `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` और `Custom` शामिल हैं; `is_udp` / `is_tcp` / `is_socket` शाखा-निर्णय के लिए उपयोग होते हैं।

`LinkCaps` एक `u16` क्षमता-बिटमैप है:

- `BATCH_SEND` / `BATCH_RECV`: बैच प्रेषण/प्राप्ति।
- `GSO` / `GRO`: प्रेषण सेगमेंटेशन ऑफ़लोड और प्राप्ति एग्रीगेशन।
- `ECN`: ECN टैग को पढ़ने और लिखने की क्षमता।
- `IPV6`: IPv6 लिंक।
- `LOCAL_ONLY`: केवल स्थानीय रूप से उपलब्ध।
- `RELIABLE_STREAM`: विश्वसनीय क्रमबद्ध स्ट्रीम वाहक; पैकेट-स्तरीय रिट्रांसमिशन और कंजेशन कंट्रोल छोड़ें।
- `MULTIPLEX_RELAY`: रिले मल्टीप्लेक्स फ़्रेम फ़ॉर्मैट।
- `MAY_FRAGMENT`: फ़्रैगमेंटेशन-मुक्त होने की गारंटी नहीं; ऊपरी MTU अन्वेषण छोड़ें।

### `RxMeta`

प्राप्ति पूर्णता मेटा-जानकारी: `len` वैध बाइट संख्या, `src` सामना-पता, `gso_seg` एग्रीगेटेड सेगमेंट संख्या, `ecn` ECN बिट, `head` प्लेनटेक्स्ट शुरू ऑफ़सेट और `buf_idx` स्लॉट इंडेक्स। `plain` बिना ऑफ़लोड जानकारी के डिफ़ॉल्ट मान बनाता है।

### `AsyncLink` और `OwnedBuf`

`OwnedBuf` पूल किए गए बफ़र के स्वामित्व का एब्स्ट्रैक्शन है: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (क्षमता अपर्याप्त होने पर `false` लौटाता है), `truncate`, `capacity`, और वैकल्पिक `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`। `Vec<u8>` इस फ़ीचर को लागू कर चुका है।

`AsyncLink<B: OwnedBuf>` रनटाइम से बंधा नहीं है; लौटाया गया future `Send` बाधा के बिना होता है:

- `meta`: `&LinkMeta` लौटाता है।
- `send_to(dst, buf)` / `recv_from(buf)`: भेजने/प्राप्त करने के बाद बफ़र वापस किया जाता है, और `(परिणाम, buf)` लौटाया जाता है।
- `recv_meta_from(buf)`: `RxMeta` संलग्न करता है; `recv_meta_bytes` सीधे `BytesMut` में प्राप्त करता है, असमर्थित बैकएंड `Unsupported` लौटाते हैं।
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: नॉन-ब्लॉकिंग फ़ास्ट पाथ, `None` का अर्थ है `WouldBlock` या असमर्थित।
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: हेडर आरक्षण, in-place एनकैप्सुलेशन और पूर्व-तैयार बफ़र भेजना।
