# रनटाइम डेटा नसलेली लिंक

ट्रान्सपोर्ट लेयरसाठी सॉकेट अंमलबजावणीपासून विभक्त लिंक मॉडेल परिभाषित करा: `LinkAddr` / `LinkMeta` पत्ता, MTU आणि क्षमता वर्णन करतात, `AsyncLink` / `OwnedBuf` मालकी परत देणाऱ्या पद्धतीने होणारे अॅसिंक्रोनस पाठवणे-मिळवणे वर्णन करतात.

मल्टीपाथ इंजिन `LinkAddr` नुसार लिंक निवडते आणि `LinkCaps` नुसार बॅचिंग, GSO, ECN व MTU शोध ठरवते; तळाशी UDP, TCP, रिले किंवा इन-मेमरी लूपबॅक आहे हे जाणून घेण्याची गरज नाही.

वायर फॉर्मॅट [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) द्वारे अंमलबजावले आहे; अॅसिंक्रोनस ड्रायव्हर [hio](https://atomgit.com/net3/hio) शी जोडता येतो.

## वापर आणि इंटरफेस

```rust
//! `LinkAddr` आणि `LinkMeta` तयार करून त्यांचे पुनरागमन-एन्कोडिंग/डिकोडिंग दर्शवणारे उदाहरण.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // एन्कोड केल्यानंतर त्याच बफरमधून डिकोड केल्यास पत्ता पूर्णपणे पुनर्स्थापित होणे आवश्यक
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // लिंक बाइंड करताना स्थिर मेटा-माहिती एकदाच भरा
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

### `LinkAddr` आणि `LinkMeta`

`LinkAddr` विविध लिंक पत्त्यांचे एकसमान लेआउट वापरून निरूपण करतो: `kind`, `port_hint`, 16 बाइट्सचा `ip` (IPv4 हा `::ffff:a.b.c.d` म्हणून संग्रहित) आणि `scope_id`; निश्चित-लांबी एन्कोडिंग `ADDR_WIRE_LEN` बाइट्सचे.

`unspec(kind)` प्लेसहोल्डर पत्ता तयार करते; `loopback_v4(port)` चाचणी आणि लूपबॅक बेंचमार्कसाठी `127.0.0.1` IPv4 लूपबॅक लिंक पत्ता तयार करते; `from_socket_addr` / `from_tcp_addr` `SocketAddr` पासून तयार करतात; `to_socket_addr` केवळ UDP/TCP पत्त्यांसाठी परिणाम परत देते; `is_v4_mapped` IPv4 मॅप्ड प्रीफिक्स आहे की नाही ते तपासते.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` पत्ता जागतिक स्तरावर रूट करता येणारा आहे की नाही ते तपासतात; खासगी नेटवर्क रेंज, CGNAT, Fake-IP, लूपबॅक, लिंक-लोकल आणि दस्तऐवजीकरण-पत्ते वगळले जातात; `mpath-pubip` आणि `mpath-doh` हीच तपासणी पुनर्वापर करतात.

`LinkMeta` हे बाइंडिंगनंतर बदलत नसलेले वर्णन आहे: लिंक क्रमांक `id`, प्रकार `kind`, क्षमता `caps`, एका पॅकेटची कमाल मर्यादा `mtu`, GSO ची कमाल सेगमेंट संख्या `gso_max_seg` आणि स्थानिक पत्ता `local`.

### पर्यायी IP एन्कोडिंग-डिकोडिंग

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 बाइटचे फॅमिली मार्कर (`0` / `4` / `6`) + 4/16 बाइट्सचा पत्ता वापरून पर्यायी IPv4/IPv6 एंडपॉइंट एन्कोड करतात; हे `bbb` आणि `msync` च्या कंट्रोल-प्लेन संदेशांसाठी पुनर्वापरात येते.

### `LinkKind` आणि `LinkCaps`

`LinkKind` मध्ये `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` आणि `Custom` यांचा समावेश आहे; `is_udp` / `is_tcp` / `is_socket` शाखा निवडण्यासाठी वापरले जातात.

`LinkCaps` हे `u16` क्षमता-बिट्स आहेत:

- `BATCH_SEND` / `BATCH_RECV`: बॅचमध्ये पाठवणे-मिळवणे.
- `GSO` / `GRO`: पाठवण्यासाठी सेगमेंटेशन ऑफलोड आणि मिळवण्यासाठी अॅग्रिगेशन.
- `ECN`: ECN मार्कर वाचता येतात आणि लिहिता येतात.
- `IPV6`: IPv6 लिंक.
- `LOCAL_ONLY`: केवळ स्थानिकरीत्या उपलब्ध.
- `RELIABLE_STREAM`: विश्वसनीय व क्रमबद्ध स्ट्रीम वाहक; पॅकेट-स्तरीय पुनर्पाठवणी आणि कंजेशन कंट्रोल वगळले जातात.
- `MULTIPLEX_RELAY`: रिले मल्टिप्लेक्स फ्रेम फॉर्मॅट.
- `MAY_FRAGMENT`: फ्रॅगमेंटेशन नसल्याची खात्री देता येत नाही; वरच्या स्तरावरील MTU शोध वगळला जातो.

### `RxMeta`

मिळवणी पूर्ण झाल्यानंतरची मेटा-माहिती: `len` वैध बाइट्सची संख्या, `src` समोरील पत्ता, `gso_seg` अॅग्रिगेट केलेल्या सेगमेंट्सची संख्या, `ecn` ECN बिट्स, `head` प्लेनटेक्स्टची सुरुवातीची ऑफसेट आणि `buf_idx` स्लॉट निर्देशांक. `plain` ऑफलोड-विरहित डीफॉल्ट मूल्य तयार करते.

### `AsyncLink` आणि `OwnedBuf`

`OwnedBuf` हे पूल केलेल्या बफरचे मालकी-आधारित एब्स्ट्रॅक्शन आहे: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (क्षमता अपुरी असल्यास `false` परत देते), `truncate`, `capacity`, तसेच पर्यायी `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ने हे वैशिष्ट्य आधीच अंमलबजावले आहे.

`AsyncLink<B: OwnedBuf>` रनटाइमशी बाइंड होत नाही आणि परत केलेल्या future मध्ये `Send` बंधन नसते:

- `meta`: `&LinkMeta` परत देते.
- `send_to(dst, buf)` / `recv_from(buf)`: पाठवणे-मिळवण्यानंतर बफर परत दिला जातो आणि `(परिणाम, buf)` परत दिला जातो.
- `recv_meta_from(buf)`: `RxMeta` सह माहिती परत देते; `recv_meta_bytes` थेट `BytesMut` मध्ये डेटा मिळवतो; समर्थित नसलेले बॅकएंड `Unsupported` परत देतात.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: नॉन-ब्लॉकिंग द्रुत पथ; `None` म्हणजे `WouldBlock` किंवा समर्थन नाही.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: हेडरसाठी जागा राखून ठेवणे, मौजूद जागेतच पॅकेट तयार करणे आणि आधीच तयार केलेले बफर पाठवणे.
