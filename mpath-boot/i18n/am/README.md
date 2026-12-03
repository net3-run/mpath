# የድርብ ክምር ቀዳዳ ማሰስ እና ባለብዙ መንገድ ማስጀመር

`mpath-boot` የባለብዙ መንገድ መተግበሪያዎችን የግንኙነት ማቋቋም ሂደት ወደ ራስ ገዝ የማስጀመር ንብርብር ይለያል፦ የSTUN ነጸብራቅ፣ በሕዝብ አውታረ መረብና በኦቨርሌይ/ውስጣዊ አውታረ መረብ የሚከናወን አራት-ቻናል ትይዩ ቀዳዳ ማሰስ፣ የUDP ውድድር፣ TCP በተመሳሳይ ጊዜ መክፈት እና አውታረ መረብ ሲቋረጥ መዝጊያ በመቀየር ማዝዋወር፤ ለ[msync](https://atomgit.com/net3/mpath/tree/main/msync) እና [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) የጋራ ያደርገዋል።

በመሠረት ደረጃ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)፣ [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)፣ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) እና [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ይጠቀማል።

ደንበኛው የRFC 8305 ትይዩ መተኪያ ይከተላል፦ UDP ቀዳዳ ማሰስ ከጀመረ 200 ms በኋላ ሁሉንም የTCP እጩዎች በአንድ ጊዜ ይደውላል፣ የመጀመሪያው ስኬታማ ግንኙነት ያሸንፋል፤ UDP ሲከለከልም ሙሉውን የቀዳዳ ማሰስ የመስኮት ጊዜ መጠበቅ አያስፈልግም። የእጩዎች መገለጫ በመጀመሪያ የአካል ማሽኑን በይነገጾች ይቃኛል፤ የሕዝብ ወይም ULA IPv6 ከሌለ v6 STUNን ይዘለላል።

## አጠቃቀም እና በይነገጽ

```rust
//! የጋራ መዝጊያ እይታ፣ የድርብ ክምር የእጩዎች መገለጫ እና ግልጽ/የተደበቁ ተሸካሚዎችን መገንባት ያሳያል።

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
    // ለጋራ አገልግሎት የሚውሉትን አራት መንገድ UDP መዝጊያዎች እና የTCP ማዳመጫ መዝጊያዎች ያጠቃልላል
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // ለባልደረባው የሚታይ IP የቀዳዳ ማሰስ እጩዎችን መገለጫ ይገንባል፣ የUDP/TCP አድራሻዎችንም ዝርዝር ያወጣል
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // በኋላ ግንኙነት ለማቋቋም ለመምረጥ፣ ውቅር የማይፈልግ ግልጽ ወይም የተደበቀ ተሸካሚ
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### የማስተላለፊያ ተሸካሚዎች

- `PlainCarrier`፦ የ`HioLink`ን ግልጽ UDP/TCP ማስተላለፊያ በቀጥታ ይጠቀማል።
- `ObfsCarrier`፦ ለእያንዳንዱ የUDP/TCP ንዑስ መንገድ `ObfsLink`ን ይተገብራል፣ ለጋራ መዝጊያ ዲሌቲፕሌክሲንግ ተስማሚ ያደርጋል።
- `AeadCarrier`፦ አቅጣጫ-ተኮር AES-256-GCM ተሸካሚ፤ ሁለቱ የቁልፍ መርሃ ግብሮች አንድ ጊዜ ብቻ ይሰፋሉ፣ በ`Rc` በኩልም ለሁሉም የቀዳዳ ማሰስ ሶኬቶች ይጋራሉ።

### የመዝጊያ ገንዳ እና የእጩዎች መገለጫ

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`፦ የሕዝብ እና የኦቨርሌይ አውታረ መረቦችን v4/v6 ትይዩ ቻናሎች ያያዛል፣ የSTUN ነጸብራቅንም ያጠናቅቃል።
- `SharedBootPool`፦ የዴሞኑን STUN ካርታዎች፣ የአካል የአውታረ መረብ ካርድ እይታ እና ማዳመጫ መዝጊያዎችን ይከማቻል፤ `fetch_refresh` / `apply_refresh` ያለ መቆለፊያ በዳራ የሚደረግ ክፍላዊ እድሳትን ይደግፋሉ።
- የጌትዌይ መዝጊያ ካርታ፦ በማስጀመር ጊዜ ነባሪ ጌትዌይን ይመረምራል፣ በRFC 6886 NAT-PMP / RFC 6887 PCP የUDP/TCP ኪራዮችን ይጠይቃል፣ እንደ ኪራዩ ቆይታ በዳራ ያድሳል፣ በማፍረስ ጊዜም ያስለቃቸዋል። እያንዳንዱ ጥያቄ አጭር የጊዜ ገደብ ይይዛል፤ ጌትዌይ ባይኖርም ወይም በCI አካባቢ ማስጀመርን አያግድም።

### ግንኙነት ማቋቋም፣ ማልቲፕሌክሲንግ እና ማዝዋወር

- `boot_client_p2p` / `boot_server_p2p`፦ በነጠላ ክፍለ ጊዜ ከእኩዮች ጋር የድርብ ክምር ግንኙነት ማቋቋም እና በዳራ የሚካሄድ የቀዳዳ ማሰስ ፈጣን መሰብሰብ።
- `boot_mux_client` / `mux_daemon_spray`፦ በጋራ የዴሞን መዝጊያ ላይ ባለብዙ ክፍለ ጊዜ የተደበቀ ግንኙነት ማቋቋም፣ የሲሜትሪክ NAT ትብብራዊ መርጨት እና TCP በተመሳሳይ ጊዜ መክፈት（`obfs_tcp_sim_open`）።
- `roam_obfs_udp`፦ አውታረ መረብ ከተቀየረ በኋላ በአዲስ UDP መዝጊያ ይመረምራል እና ያለውን ባለብዙ መንገድ ክፍለ ጊዜ ያዛውራል።
