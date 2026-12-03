# ద్వి-స్టాక్ హోల్‌పంచ్ & మల్టీ-పాథ్ బూట్‌స్ట్రాపింగ్

`mpath-boot` బహుళ-మార్గ అప్లికేషన్‌ల కనెక్షన్ ఏర్పాటు ప్రక్రియను స్వతంత్క బూట్‌స్ట్రాపింగ్ పొరగా విడదీస్తుంది: STUN రిఫ్లెక్షన్, పబ్లిక్ & ఓవర్‌లాపింగ్/ఇన్‌నెట్ నాలుగు ఛానెల్‌ల పార్సల్ హోల్‌పంచ్, UDP రేస్, TCP సైమల్టేనీయస్ ఓపెన్, ఇంటర్‌నెట్ డిస్కనెక్షన్‌ వద్ద పోర్ట్‌ రోమింగ్ — [msync](https://atomgit.com/net3/mpath/tree/main/msync) & [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) రెండింటికీ ఉపయోగపడుతుంది.

దోమట్టె పొరలో [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) & [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ఉపయోగిస్తోంది.

క్లయింట్ RFC 8305 ప్రకారం పార్సల్ ఫాల్‌బ్యాక్ అనుసరిస్తుంది: UDP హోల్‌పంచ్ స్టార్ట్ తర్వాత 200 ms లో అన్ని TCP క్యాండీడేట్‌లకు ఒకేసేర్ కాల్ చేస్తుంది, ముందుగా సక్సెస్ అయ్యేది విజేత; UDP బ్లాక్ అయినప్పుడు మొత్తం పంచ్ విండో వేచి ఉండదు. క్యాండీడేట్ ప్రొఫైల్ ముందుగా లోకల్ ఇంటర్‌ఫేస్‌లను స్కాన్ చేస్తుంది, పబ్లిక్ లేదా ULA IPv6 లేనప్పుడు v6 STUN స్కిప్ చేస్తుంది.

## యూజ్ & ఇంటర్‌ఫేస్

```rust
//! షేర్డ్ పోర్ట్ వ్యూ, ద్వి-స్టాక్ క్యాండీడేట్ ప్రొఫైల్, క్లార్ట్‌టెక్స్ట్/బ్లిట్టర్డ్ క్యారియర్‌లను క్రమించే విధానాన్ని చూపిస్తుంది.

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
    // షేర్డ్ నాలుగు-ట్రాక్ UDP పోర్ట్లు & TCP లిసెనింగ్ పోర్ట్లను సమగ్రం చేస్తుంది
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // కౌంటర్‌పార్టి వీక్షేయ IP ఆధారంగా హోల్‌పంచ్ క్యాండీడేట్ ప్రొఫైల్ నిర్మిస్తుంది, UDP/TCP అడ్రస్‌ల జాబితాను తీసుకుస్తుంది
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // తదుపరి కనెక్షన్ కోసం ఎంచుకోవడానికి జీరో-కాన్ఫిగ్ క్లార్ట్‌టెక్స్ట్ లేదా బ్లిట్టర్డ్ క్యారియర్
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ట్రాన్స్‌పోర్ట్ క్యారియర్లు

- `PlainCarrier`: `HioLink` క్లార్ట్‌టెక్స్ట్ UDP/TCP ట్రాన్స్‌పోర్ట్‌ను నేరుగా ఉపయోగిస్తుంది.
- `ObfsCarrier`: ప్రతి UDP/TCP సబ్-పాత్‌కు `ObfsLink` అప్లై చేస్తుంది, షేర్డ్ పోర్ట్ డీమల్‌ప్లక్సింగ్‌కు అనుగుణంగా ఉంటుంది.
- `AeadCarrier`: డైరెక్షనల్ AES-256-GCM క్యారియర్; రెండు కీ షెడ్యూల్‌లు ఒకసారి మాత్రమే ఎక్స్‌పాండ్ అయి `Rc` ద్వారా అన్ని పంచ్ సాక్‌సెట్‌లకు షేర్ అవుతాయి.

### పోర్ట్ పూల్ & క్యాండీడేట్ ప్రొఫైల్

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: పబ్లిక్ & ఓవర్‌లాపింగ్ వర్క్‌నిట్‌ల v4/v6 పార్సల్ ఛానెల్‌లను బైండ్ చేసి STUN రిఫ్లెక్షన్‌ను పూర్తి చేస్తుంది.
- `SharedBootPool`: డీమెన్‌ల STUN మ్యాపింగ్, లోకల్ నెట్‌కార్డ్ వ్యూ & లిసెనింగ్ పోర్ట్లను కేషు చేస్తుంది; `fetch_refresh` / `apply_refresh` లాక్‌ఫ్రీ బ్యాక్‌గ్రౌండ్ ఇంక్రీమెంటల్ రిఫ్రెష్‌ను సపోర్ట్ చేస్తాయి.
- గేట్‌వే పోర్ట్ మ్యాపింగ్: స్టార్ట్ అవుతూనే డీఫాల్ట్ గేట్‌వే‌ను ప్రోబ్ చేస్తుంది, RFC 6886 NAT-PMP / RFC 6887 PCP ద్వారా UDP/TCP లీజులు అడిగి ఉంచుతుంది, బ్యాక్‌గ్రౌండ్‌లో లీజ్ టైమ్‌బేస్‌డ్ రీన్యూలు & డెస్ట్రక్షన్ వద్ద రిలీజ్. ప్రతి రిక్వెస్ట్‌కు షార్ట్ టైమౌట్ ఉంటుంది, గేట్‌వే లేదా CI ఎన్‌వైరాన్‌మెంట్‌లలో బూట్‌స్ట్రాపింగ్ బ్లాక్ అవ్వదు.

### కనెక్షన్, రీయూజ్ & రోమింగ్

- `boot_client_p2p` / `boot_server_p2p`: సింగిల్-సెషన్ పీ-ట్-పీ ద్వి-స్టాక్ కనెక్షన్ ఏర్పాటు & బ్యాక్‌గ్రౌండ్ పంచ్ హాట్-అగ్గ్రిగేషన్.
- `boot_mux_client` / `mux_daemon_spray`: షేర్డ్ డీమెన్ పోర్ట్‌పై మల్టీ-సెషన్ బ్లిట్టర్డ్ కనెక్షన్, సిమెట్రిక్ NAT కోఆపరేటివ్ స్ప్రే & TCP సైమల్టేనీయస్ ఓపెన్ (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: నెట్‌వర్క్ స్విచ్ తర్వాత కొత్త UDP పోర్ట్‌తో ప్రోబ్ చేసి పేరంట మల్టీ-పాథ్ సెషన్‌ను మైగ్రేట్ చేస్తుంది.
