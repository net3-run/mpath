# ରନ୍‌ଟାଇମ୍ ଡାଟାଗ୍ରାମ୍ ଲିଙ୍କ୍ ନାହିଁ

ଟ୍ରାନ୍ସପୋର୍ଟ ଲେୟର୍ ପାଇଁ ସକେଟ୍ କାର୍ଯ୍ୟାନ୍ୱୟନଠାରୁ ଅଲଗା ଲିଙ୍କ୍ ମଡେଲ୍ ପରିଭାଷିତ କରାଯାଏ: `LinkAddr` / `LinkMeta` ଠିକଣା, MTU ଓ କ୍ଷମତାକୁ ବର୍ଣ୍ଣନା କରେ, ଆଉ `AsyncLink` / `OwnedBuf` ମାଲିକାନା ଫେରାଇଦେବା ପଦ୍ଧତିରେ ଆସିଙ୍କ୍ରୋନସ୍ ପଠନ-ଗ୍ରହଣକୁ ବର୍ଣ୍ଣନା କରେ।

ମଲ୍ଟିପାଥ୍ ଇଞ୍ଜିନ୍ `LinkAddr` ଅନୁସାରେ ଲିଙ୍କ୍ ଚୟନ କରେ ଏବଂ `LinkCaps` ଅନୁସାରେ ବ୍ୟାଚ୍ ପ୍ରକ୍ରିୟାକରଣ, GSO, ECN ଓ MTU ଖୋଜାକୁ ନିର୍ଣ୍ଣୟ କରେ; ଅଧୋଲେୟର୍ UDP, TCP, ରିଲେ କିମ୍ବା ମେମୋରି ଲୁପ୍‌ବ୍ୟାକ୍—ଏହା ଜାଣିବା ଆବଶ୍ୟକ ନୁହେଁ।

ୱାୟର୍ ଫର୍ମାଟ୍ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ଦ୍ୱାରା କାର୍ଯ୍ୟାନ୍ୱୟନ କରାଯାଏ; ଆସିଙ୍କ୍ରୋନସ୍ ଡ୍ରାଇଭର୍ [hio](https://atomgit.com/net3/hio) ସହ ସଂଯୋଗ କରାଯାଇପାରେ।

## ବ୍ୟବହାର ଓ ଇଣ୍ଟରଫେସ୍

```rust
//! `LinkAddr` ଓ `LinkMeta` ଗଠନ କରି ସେଗୁଡ଼ିକୁ ଆଗପଛ କରି ଏନ୍‌କୋଡ୍ ଓ ଡିକୋଡ୍ କରିବାର ଉଦାହରଣ।

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // ଏନ୍‌କୋଡ୍ ପରେ ସେହି ବଫର୍‌ରୁ ଡିକୋଡ୍ କଲେ ଠିକଣା ସମ୍ପୂର୍ଣ୍ଣ ଭାବେ ପୁନରୁଦ୍ଧାର ହେବା ଉଚିତ
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // ଲିଙ୍କ୍ ବାଇଣ୍ଡ୍ କରିବାବେଳେ ଥରେରେ ସ୍ଥିର ମେଟାଡାଟା ପୂରଣ କରାଯାଏ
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

### `LinkAddr` ଓ `LinkMeta`

`LinkAddr` ଏକ ସମାନ ଲେଆଉଟ୍ ବ୍ୟବହାର କରି ବିଭିନ୍ନ ଲିଙ୍କ୍ ଠିକଣାକୁ ପ୍ରକାଶ କରେ: `kind`, `port_hint`, 16 ବାଇଟ୍ `ip` (IPv4କୁ `::ffff:a.b.c.d` ଭାବେ ସଂରକ୍ଷଣ) ଓ `scope_id`; ଏହାକୁ `ADDR_WIRE_LEN` ବାଇଟ୍‌ର ସ୍ଥିର-ଦୈର୍ଘ୍ୟ ଏନ୍‌କୋଡିଂରେ ସଜାଯାଏ।

`unspec(kind)` ଏକ ପ୍ଲେସ୍‌ହୋଲ୍ଡର୍ ଠିକଣା ସୃଷ୍ଟି କରେ; `loopback_v4(port)` ପରୀକ୍ଷଣ ଓ ଲୁପ୍‌ବ୍ୟାକ୍ ବେଞ୍ଚମାର୍କ୍ ପାଇଁ `127.0.0.1`ର IPv4 ଲୁପ୍‌ବ୍ୟାକ୍ ଲିଙ୍କ୍ ଠିକଣା ଗଠନ କରେ; `from_socket_addr` / `from_tcp_addr` `SocketAddr`ରୁ ଠିକଣା ଗଠନ କରେ; `to_socket_addr` କେବଳ UDP/TCP ଠିକଣା ପାଇଁ ଫଳାଫଳ ଫେରାଏ; `is_v4_mapped` IPv4 ମ୍ୟାପ୍ ପ୍ରିଫିକ୍ସ ଅଛି କି ନାହିଁ ଯାଞ୍ଚ କରେ।

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ଠିକଣାଟି ବିଶ୍ୱବ୍ୟାପୀ ରାଉଟ୍‌ଯୋଗ୍ୟ କି ନାହିଁ ଯାଞ୍ଚ କରେ; ଏହା ଘରୋଇ ନେଟୱର୍କ ସେଗମେଣ୍ଟ, CGNAT, Fake-IP, ଲୁପ୍‌ବ୍ୟାକ୍, ଲିଙ୍କ୍-ଲୋକାଲ୍ ଓ ଡକ୍ୟୁମେଣ୍ଟେସନ୍ ଠିକଣାକୁ ବାଦ୍ ଦିଏ; `mpath-pubip` ଓ `mpath-doh` ମଧ୍ୟ ଏହି ଯାଞ୍ଚ ପ୍ରଣାଳୀକୁ ପୁନଃବ୍ୟବହାର କରେ।

`LinkMeta` ହେଉଛି ବାଇଣ୍ଡ୍ ହେବା ପରେ ଆଉ ପରିବର୍ତ୍ତନ ହେଉନଥିବା ବର୍ଣ୍ଣନା: ଲିଙ୍କ୍ ନମ୍ବର `id`, ପ୍ରକାର `kind`, କ୍ଷମତା `caps`, ଏକ ପ୍ୟାକେଟ୍‌ର ସର୍ବାଧିକ ଆକାର `mtu`, GSOର ସର୍ବାଧିକ ସେଗମେଣ୍ଟ ସଂଖ୍ୟା `gso_max_seg` ଓ ସ୍ଥାନୀୟ ଠିକଣା `local`।

### ବୈକଳ୍ପିକ IP ଏନ୍‌କୋଡିଂ ଓ ଡିକୋଡିଂ

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1-ବାଇଟ୍ ପରିବାର ଚିହ୍ନ (`0` / `4` / `6`) + 4/16 ବାଇଟ୍ ଠିକଣା ଏନ୍‌କୋଡିଂ ବ୍ୟବହାର କରି ବୈକଳ୍ପିକ IPv4/IPv6 ଏଣ୍ଡପଏଣ୍ଟକୁ ଏନ୍‌କୋଡ୍ କରେ; ଏହା `bbb` ଓ `msync`ର କଣ୍ଟ୍ରୋଲ୍-ପ୍ଲେନ୍ ସନ୍ଦେଶ ପାଇଁ ପୁନଃବ୍ୟବହୃତ ହୁଏ।

### `LinkKind` ଓ `LinkCaps`

`LinkKind`ରେ `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ଓ `Custom` ଅନ୍ତର୍ଭୁକ୍ତ; `is_udp` / `is_tcp` / `is_socket` ଶାଖା ନିର୍ଣ୍ଣୟ ପାଇଁ ବ୍ୟବହୃତ ହୁଏ।

`LinkCaps` ହେଉଛି `u16` କ୍ଷମତା ବିଟ୍‌ଗୁଡ଼ିକ:

- `BATCH_SEND` / `BATCH_RECV`: ବ୍ୟାଚ୍‌ରେ ପଠନ-ଗ୍ରହଣ।
- `GSO` / `GRO`: ପଠନ ସେଗମେଣ୍ଟ ଅନଲୋଡିଂ ଓ ଗ୍ରହଣ ସମାହାର।
- `ECN`: ECN ଟ୍ୟାଗ୍ ପଢ଼ି ଓ ଲେଖିହେବ।
- `IPV6`: IPv6 ଲିଙ୍କ୍।
- `LOCAL_ONLY`: କେବଳ ସ୍ଥାନୀୟ ଭାବେ ଉପଲବ୍ଧ।
- `RELIABLE_STREAM`: ବିଶ୍ୱସନୀୟ ଓ କ୍ରମବଦ୍ଧ ଷ୍ଟ୍ରିମ୍ ବାହକ; ପ୍ୟାକେଟ୍-ସ୍ତରର ପୁନଃପଠନ ଓ କନ୍‌ଜେସ୍ନ ନିୟନ୍ତ୍ରଣକୁ ଛାଡ଼ିଦିଏ।
- `MULTIPLEX_RELAY`: ରିଲେ ମଲ୍ଟିପ୍ଲେକ୍ସ ଫ୍ରେମ୍ ଫର୍ମାଟ୍।
- `MAY_FRAGMENT`: ଫ୍ରାଗମେଣ୍ଟ ନହେବାର ନିଶ୍ଚିତତା ନାହିଁ; ଉପର-ଦିଗର MTU ଖୋଜାକୁ ଛାଡ଼ିଦିଏ।

### `RxMeta`

ଗ୍ରହଣ ସମ୍ପୂର୍ଣ୍ଣ ହେବା ପରର ମେଟାଡାଟା: `len` ବୈଧ ବାଇଟ୍ ସଂଖ୍ୟା, `src` ବିପରୀତ ପକ୍ଷର ଠିକଣା, `gso_seg` ସମାହୃତ ସେଗମେଣ୍ଟ ସଂଖ୍ୟା, `ecn` ECN ବିଟ୍, `head` ପ୍ଲେନ୍‌ଟେକ୍ସଟ୍‌ର ଆରମ୍ଭ ଅଫସେଟ୍ ଓ `buf_idx` ସ୍ଲଟ୍ ସୂଚକ। `plain` ଅନଲୋଡିଂ-ବିହୀନ ଡିଫଲ୍ଟ ମୂଲ୍ୟ ଗଠନ କରେ।

### `AsyncLink` ଓ `OwnedBuf`

`OwnedBuf` ହେଉଛି ପୁଲ୍‌କୃତ ବଫର୍‌ର ମାଲିକାନା ଅମୂର୍ତ୍ତିକରଣ: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (କ୍ଷମତା ଅପର୍ଯ୍ୟାପ୍ତ ହେଲେ `false` ଫେରାଏ), `truncate`, `capacity`, ଏବଂ ବୈକଳ୍ପିକ `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`। `Vec<u8>` ଏହି ଫିଚର୍‌କୁ ପୂରଣ କରିସାରିଛି।

`AsyncLink<B: OwnedBuf>` ରନ୍‌ଟାଇମ୍ ସହ ବାଇଣ୍ଡ୍ ହୁଏନାହିଁ ଏବଂ ଫେରାଇଥିବା futureରେ `Send` ବାଧ୍ୟତା ନଥାଏ:

- `meta`: `&LinkMeta` ଫେରାଏ।
- `send_to(dst, buf)` / `recv_from(buf)`: ପଠନ-ଗ୍ରହଣ ପରେ ବଫର୍ ଫେରାଇଦେଇ `(ଫଳାଫଳ, buf)` ଫେରାଏ।
- `recv_meta_from(buf)`: `RxMeta` ସହିତ ଡାଟା ଗ୍ରହଣ କରେ; `recv_meta_bytes` ସିଧାସଳଖ `BytesMut`ରେ ଡାଟା ଗ୍ରହଣ କରେ, ଯାହାକୁ ସମର୍ଥନ ନକରୁଥିବା ବ୍ୟାକଏଣ୍ଡ୍ `Unsupported` ଫେରାଏ।
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: ନନ୍-ବ୍ଲକିଂ ଦ୍ରୁତ ପଥ; `None` ଅର୍ଥ `WouldBlock` କିମ୍ବା ସମର୍ଥନ ନାହିଁ।
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: ହେଡର୍ ପାଇଁ ସ୍ଥାନ ସଂରକ୍ଷଣ, ଇନ୍-ପ୍ଲେସ୍ ଏନ୍‌କ୍ୟାପ୍ସୁଲେସନ୍ ଓ ପୂର୍ବରୁ ପ୍ରସ୍ତୁତ ବଫର୍ ପଠାଇବା।
