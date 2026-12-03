# ଦ୍ୱି-ଷ୍ଟେକ୍ ହୋଲ୍ ପଞ୍ଚିଂ ଏବଂ ମଲ୍ଟି-ପାଥ୍ ବୁଟଷ୍ଟ୍ରାପିଂ

`mpath-boot` ମଲ୍ଟି-ପାଥ୍ ଆପ୍ଲିକେସନ୍‌ର ସଂଯୋଗ ସ୍ଥାପନ ପ୍ରକ୍ରିୟାକୁ ସ୍ୱାଧୀନ ବୁଟଷ୍ଟ୍ରାପ୍ ସ୍ତରରେ ନିଅଞ୍ଚିତ: STUN ପ୍ରତିବିମ୍ବନ, ପବ୍ଲିକ୍ ଓ ଓଭରଲେ/ଇନ୍‌ଟ୍ରାନେଟ୍ ଚାରୋଟି ଚ୍ୟାନେଲ୍ ସମାନ୍ତର ହୋଲ୍ ପଞ୍ଚିଂ, UDP ରେସ୍, TCP ସମକାଳୀନ ଓପେନ୍ ଏବଂ ନେଟୱର୍କ ବିଚ୍ଛିନ୍ନତା ସମୟରେ ପୋର୍ଟ ରୋଏମିଂ, ଯାହା [msync](https://atomgit.com/net3/mpath/tree/main/msync) ଓ [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) ଉଭୟଙ୍କ ପାଇଁ ଅବଧାରଣ।

ମୌଳିକ ସ୍ତରରେ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ଓ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ବ୍ୟବହାର କରାଯାଏ।

କ୍ଲାଇଏଣ୍ଟ RFC 8305 ଅନୁଯାୟୀ ସମାନ୍ତର ବିକଳ୍ପ: UDP ହୋଲ୍ ପଞ୍ଚିଂ ଆରମ୍ଭ 200 ms ପରେ ସମସ୍ତ TCP ପ୍ରାର୍ଥୀକୁ ଏକକାଳୀନ ଦିଆଯାଏ, ପ୍ରଥମ ସଫଳ ଜିଏ, UDP ଅବରୋଧିତ ହେଲେ ସମ୍ପୂର୍ଣ୍ଣ ହୋଲ୍ ପଞ୍ଚିଂ ୱିଣ୍ଡୋ ଅପେକ୍ଷା କରାଯାଏ ନାହିଁ। ପ୍ରାର୍ଥୀ ପ୍ରୋଫାଇଲ୍ ପ୍ରଥମେ ଲୋକାଲ୍ ଇଣ୍ଟରଫେସ୍ ଛଣାଏ, ପବ୍ଲିକ୍ କିମ୍ବା ULA IPv6 ନଥିଲେ v6 STUN ଛଡ଼ାଇ ଦିଆଯାଏ।

## ବ୍ୟବହାର ଓ ଆଇଞ୍ଟରଫେସ୍

```rust
//! ସେଆରେଡ୍ ପୋର୍ଟ ବିୱ, ଦ୍ୱି-ଷ୍ଟେକ୍ ପ୍ରାର୍ଥୀ ପ୍ରୋଫାଇଲ୍ ଓ ପ୍ଲେନ୍‌ଟେକ୍ସଟ୍/ଅବସଫ୍ୟୁଡେଡ୍ କାର୍ଯ୍ଯକାରୀ ନିର୍ମାଣର ପ୍ରଦର୍ଶନ।

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // ସାଧାରଣ ଚାରି-ଟ୍ରାକ୍ UDP ପୋର୍ଟ ଏବଂ TCP ଲିଷ୍ଟେନ୍ ପୋର୍ଟର ସାରଂଶ
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // ପ୍ରତିଦ୍ୱନ୍ଦୀ ଦୃଶ୍ୟମାନ IP ପାଇଁ ହୋଲ୍ ପଞ୍ଚିଂ ପ୍ରାର୍ଥୀ ପ୍ରୋଫାଇଲ୍ ନିର୍ମାଣ କରି, UDP/TCP ସଦିସ୍ ଲିଷ୍ଟ୍ ନିର୍ବାଚନ
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // ପରବର୍ତ୍ତୀ ସଂଯୋଗ ସ୍ଥାପନ ଚୟନ ପାଇଁ ଜିରୋ-କନଫିଗ ପ୍ଲେନ୍‌ଟେକ୍ସଟ୍ କିମ୍ବା ଅବସଫ୍ୟୁଡେଡ୍ କାର୍ଯ୍ଯକାରୀ
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ପ୍ରସାରଣ କାର୍ଯ୍ଯକାରୀ

- `PlainCarrier`: `HioLink` ର ସ୍ପଷ୍ଟ UDP/TCP ପ୍ରସାରଣ ସମ୍ପ୍ରତେକ୍ତ ବ୍ୟବହାର।
- `ObfsCarrier`: ପ୍ରତ୍ୟେକ UDP/TCP ସବ୍-ପାଥ୍ ପାଇଁ `ObfsLink` ପ୍ରୟୋଗ, ସେଆରେଡ୍ ପୋର୍ଟ ଡିମଲ୍ଟିପ୍ଲେକ୍ସିଂ ପାଇଁ ଉପଯୁକ୍ତ।
- `AeadCarrier`: ଦିଗ-ନିର୍ଭର AES-256-GCM କାର୍ଯ୍ଯକାରୀ, ଦୁଇଟି କି-ସ୍ୱେଡ୍ୟୁଲିଂ ଥରେ ମାତ୍ର ବିସ୍ତାରିତ ଏବଂ `Rc` ଦ୍ୱାରା ସମସ୍ତ ହୋଲ୍ ପଞ୍ଚିଂ ସୋକେଟ୍‌କୁ ସେଆରେଡ୍।

### ପୋର୍ଟ ପୋଲ ଓ ପ୍ରାର୍ଥୀ ପ୍ରୋଫାଇଲ୍

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: ପବ୍ଲିକ୍ ଓ ଓଭରଲେନର v4/v6 ସମାନ୍ତର ଚ୍ୟାନେଲ୍ ବାଇନ୍ଡ୍ କରି, STUN ପ୍ରତିବିମ୍ବନ ସମ୍ପୂର୍ଣ୍ଣ।
- `SharedBootPool`: ଡିମନ୍ ପ୍ରକ୍ରିୟାର STUN ମ୍ୟାପିଂ, ଲୋକାଲ୍ ନେଟୱର୍କ କାର୍ଡ ବିୱ ଓ ଲିଷ୍ଟେନ୍ ପୋର୍ଟ ଅବଧାରଣ; `fetch_refresh` / `apply_refresh` ଅଲକ୍ ମୁକ୍ତ ପୃଷ୍ଠଭୂମି ଏକ-ଅଞ୍ଚ ଅପଡେତ୍ସ ସମର୍ଥନ।
- ଗେଟୱେ ପୋର୍ଟ ମ୍ୟାପିଂ: ଆରମ୍ଭ ସମୟରେ ସ୍ୱଚ୍ଛଳ ଗେଟୱେ ଅନ୍ୱେଷଣ, RFC 6886 NAT-PMP / RFC 6887 PCP ଅନୁଯାୟୀ UDP/TCP ରିଜ୍‌ବେସନ ଆବେଦନ, ପୃଷ୍ଠଭୂମିରେ ଲିଜ୍ ଅବଧି ଅନୁଯାୟୀ ପୁନରୁତ୍ତାପନ ଏବଂ ବିଧାୟକ ସମୟରେ ମୁକ୍ତ। ପ୍ରତ୍ୟେକ ଆବେଦନ ସଂକ୍ଷିପ୍ତ ଟାଇମ୍-ଆଉଟ୍ ସହ, ଗେଟୱେ ନା CI ପରିବେଶରେ ବୁଟଷ୍ଟ୍ରାପ୍ ଅବରୋଧିତ ହୁଏ ନାହିଁ।

### ସଂଯୋଗ ସ୍ଥାପନ, ପୁନର୍ବ୍ୟବହାର ଓ ରୋଏମିଂ

- `boot_client_p2p` / `boot_server_p2p`: ଗୋଟିଏ ସେସନ୍ ପଏଣ୍ଟ-ଟୁ-ପଏଣ୍ଟ ଦ୍ୱି-ଷ୍ଟେକ୍ ସଂଯୋଗ ସ୍ଥାପନ ଏବଂ ପୃଷ୍ଠଭୂମି ହୋଲ୍ ପଞ୍ଚିଂ ଗରମ୍ ଏକୀକରଣ।
- `boot_mux_client` / `mux_daemon_spray`: ସେଆରେଡ୍ ଡିମନ୍ ପୋର୍ଟ ଉପରେ ମଲ୍ଟି-ସେସନ୍ ଅବସଫ୍ୟୁଡେଡ୍ ସଂଯୋଗ ସ୍ଥାପନ, ପ୍ରତିଛବିକ NAT ସହକାରୀ ଷ୍ଟ୍ପ୍ରେଇଂ ଏବଂ TCP ସମକାଳୀନ ଓପେନ୍ (`obfs_tcp_sim_open`)।
- `roam_obfs_udp`: ନେଟୱର୍କ ବଦଳିବାର ପରେ ନୂତନ UDP ପୋର୍ଟରେ ଅନ୍ୱେଷଣ କରି ଅଧିକୃତ ମଲ୍ଟି-ପାଥ୍ ସେସନ୍ ସ୍ଥାନାନ୍ତରଣ।
