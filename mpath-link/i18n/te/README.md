# రన్‌టైమ్ డేటాగ్రామ్ లింక్ లేదు

ట్రాన్స్‌పోర్ట్ లేయర్‌కు సాకెట్ అమలు నుంచి విడిపెట్టిన లింక్ మోడల్‌ను నిర్వచిస్తుంది: `LinkAddr` / `LinkMeta` చిరునామా, MTU మరియు సామర్థ్యాలను వివరిస్తాయి; `AsyncLink` / `OwnedBuf` యాజమాన్యాన్ని తిరిగి అప్పగించే రీతిలో అసింక్రనస్ పంపడం/స్వీకరించడాన్ని వివరిస్తాయి.

మల్టీపాత్ ఇంజిన్ `LinkAddr` ఆధారంగా లింక్‌ను ఎంచుకుంటుంది, `LinkCaps` ఆధారంగా బ్యాచ్ ప్రాసెసింగ్, GSO, ECN మరియు MTU డిటెక్షన్‌ను నిర్ణయిస్తుంది; అడుగు స్థాయిలో UDP, TCP, రిలే లేదా మెమరీ లూప్‌బ్యాక్‌లలో ఏది ఉందో తెలుసుకోవాల్సిన అవసరం లేదు.

వైర్ ఫార్మాట్‌ను [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) అమలు చేస్తుంది; అసింక్రనస్ డ్రైవర్‌ను [hio](https://atomgit.com/net3/hio)తో అనుసంధానించవచ్చు.

## వినియోగం మరియు ఇంటర్‌ఫేస్

```rust
//! `LinkAddr` మరియు `LinkMeta`లను నిర్మించి, రౌండ్‌ట్రిప్‌లో ఎన్‌కోడ్/డీకోడ్ చేయడాన్ని ప్రదర్శిస్తుంది.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // ఎన్‌కోడ్ చేసిన తర్వాత అదే బఫర్‌లో డీకోడ్ చేస్తే, చిరునామా పూర్తిగా పునరుద్ధరించబడాలి
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // లింక్‌ను బైండ్ చేసేటప్పుడు స్థిర మెటాడేటాను ఒక్కసారే నింపాలి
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

### `LinkAddr` మరియు `LinkMeta`

`LinkAddr` వివిధ లింక్ చిరునామాలను ఏకీకృత లేఅవుట్‌తో సూచిస్తుంది: `kind`, `port_hint`, 16 బైట్ల `ip` (IPv4ను `::ffff:a.b.c.d`గా నిల్వ చేస్తుంది) మరియు `scope_id`; ఇది `ADDR_WIRE_LEN` బైట్ల స్థిర-పొడవు ఎన్‌కోడింగ్‌గా ఉంటుంది.

`unspec(kind)` ఒక ప్లేస్‌హోల్డర్ చిరునామాను సృష్టిస్తుంది; `loopback_v4(port)` పరీక్షలు మరియు లూప్‌బ్యాక్ బెంచ్‌మార్క్‌ల కోసం `127.0.0.1` IPv4 లూప్‌బ్యాక్ లింక్ చిరునామాను నిర్మిస్తుంది; `from_socket_addr` / `from_tcp_addr` `SocketAddr` నుంచి చిరునామాను నిర్మిస్తాయి; `to_socket_addr` UDP/TCP చిరునామాలకు మాత్రమే ఫలితాన్ని తిరిగిస్తుంది; `is_v4_mapped` IPv4 మ్యాపింగ్ ప్రీఫిక్స్ ఉందో లేదో నిర్ధారిస్తుంది.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` చిరునామా ప్రపంచవ్యాప్తంగా రూట్ చేయదగినదా అని నిర్ధారిస్తాయి; ప్రైవేట్ నెట్‌వర్క్ సెగ్మెంట్లు, CGNAT, Fake-IP, లూప్‌బ్యాక్, లింక్-లోకల్ మరియు డాక్యుమెంటేషన్ చిరునామాలను మినహాయిస్తాయి; `mpath-pubip` మరియు `mpath-doh` ఈ నిర్ధారణల సమితినే పునఃఉపయోగిస్తాయి.

`LinkMeta` బైండ్ చేసిన తర్వాత మారని వివరణ: లింక్ సంఖ్య `id`, రకం `kind`, సామర్థ్యాలు `caps`, ఒక్క ప్యాకెట్‌కు గరిష్ఠ పొడవు `mtu`, GSO గరిష్ఠ సెగ్మెంట్ల సంఖ్య `gso_max_seg` మరియు స్థానిక చిరునామా `local`.

### ఐచ్ఛిక IP ఎన్‌కోడింగ్/డీకోడింగ్

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 బైట్ ఫ్యామిలీ ట్యాగ్ (`0` / `4` / `6`) + 4/16 బైట్ల చిరునామా ఎన్‌కోడింగ్‌ను ఉపయోగించి ఐచ్ఛిక IPv4/IPv6 ఎండ్‌పాయింట్‌లను ఎన్‌కోడ్/డీకోడ్ చేస్తాయి; ఇవి `bbb` మరియు `msync` నియంత్రణ-ప్లేన్ సందేశాలలో పునఃఉపయోగించబడతాయి.

### `LinkKind` మరియు `LinkCaps`

`LinkKind`లో `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` మరియు `Custom` ఉన్నాయి; `is_udp` / `is_tcp` / `is_socket` షాఖా నిర్ణయాలకు ఉపయోగపడతాయి.

`LinkCaps` ఒక `u16` సామర్థ్య బిట్ల సమితి:

- `BATCH_SEND` / `BATCH_RECV`: బ్యాచ్‌లో పంపడం/స్వీకరించడం.
- `GSO` / `GRO`: పంపే సెగ్మెంటేషన్ అన్‌లోడ్ మరియు స్వీకరించే అగ్రీగేషన్.
- `ECN`: ECN ట్యాగ్‌ను చదవడం/రాసడం.
- `IPV6`: IPv6 లింక్.
- `LOCAL_ONLY`: స్థానికంగా మాత్రమే అందుబాటులో ఉంటుంది.
- `RELIABLE_STREAM`: విశ్వసనీయమైన, క్రమబద్ధమైన స్ట్రీమ్ క్యారియర్; ప్యాకెట్-స్థాయి పునఃప్రసారం మరియు కాంజెషన్ కంట్రోల్‌ను విస్మరిస్తుంది.
- `MULTIPLEX_RELAY`: రిలే మల్టిప్లెక్స్ ఫ్రేమ్ ఫార్మాట్.
- `MAY_FRAGMENT`: ఫ్రాగ్‌మెంటేషన్ జరగదని హామీ ఇవ్వలేము, పై MTU పరిశోధనను దాటవేయండి.

### `RxMeta`

స్వీకరణ పూర్తి అయినప్పుడు లభించే మెటా-తథ్యం: `len` చెల్లుబాటైన బైట్‌ల సంఖ్య, `src` ఎదుటివైపు చిరునామా, `gso_seg` ఏకీకృత సెగ్‌మెంట్‌ల సంఖ్య, `ecn` ECN బిట్, `head` ప్లెయిన్‌టెక్స్ట్ ప్రారంభ ఆఫ్‌సెట్, `buf_idx` స్లాట్ సూచిక. `plain` అన్‌లోడ్‌తో సంబంధం లేని డీఫాల్ట్ విలువను నిర్మిస్తుంది.

### `AsyncLink` మరియు `OwnedBuf`

`OwnedBuf` అనేది పూల్ చేసిన బఫర్‌ల యాజమాన్యానికి సంబంధించిన అబ్‌స్ట్రాక్షన్: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (కెపాసిటీ తక్కువైతే `false` తిరిగిస్తుంది), `truncate`, `capacity`, అలాగే ఐచ్ఛికంగా `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ఈ ట్రెట్‌ను ఇప్పటికే అమలు చేసింది.

`AsyncLink<B: OwnedBuf>` రన్‌టైమ్‌కు బంధించబడదు; తిరిగి ఇచ్చే future‌కు `Send` నిర్బంధం ఉండదు:

- `meta`: `&LinkMeta`ను తిరిగిస్తుంది.
- `send_to(dst, buf)` / `recv_from(buf)`: పంపిన/స్వీకరించిన తర్వాత బఫర్‌ను తిరిగి ఇచ్చి `(ఫలితం, buf)` తిరిగిస్తుంది.
- `recv_meta_from(buf)`: `RxMeta`ను అనుబంధంగా అందిస్తుంది; `recv_meta_bytes` నేరుగా `BytesMut`లోకి స్వీకరిస్తుంది, మద్దతు లేని బ్యాకెండ్‌లు `Unsupported` తిరిగిస్తాయి.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: బ్లాక్ చేయని వేగవంతమైన పాస్‌లు; `None` అంటే `WouldBlock` లేదా మద్దతు లేదని సూచిస్తుంది.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: హెడర్‌కు స్థలాన్ని కేటాయించడం, స్థానంలోనే ఎన్‌క్యాప్సులేట్ చేయడం మరియు ముందుగానే సిద్ధం చేసిన బఫర్‌ను పంపడం.
