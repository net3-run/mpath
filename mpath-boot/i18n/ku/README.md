# Hole punching ya dual-stack û destpêkirina rêyên pirjimar

`mpath-boot` pêvajoya avakirina girêdanê ya sepanên rêyên pirjimar dike qateke destpêkirinê ya serbixwe: refleksa STUN, hole punching-a hevdem a çar-kanal li ser torê giştî û torên overlay/hundurîn, pêşbaziya UDP, vekirina hevdem ya TCP û roaming bi guhertina portê piştî qutbûna torê, ku ji bo [msync](https://atomgit.com/net3/mpath/tree/main/msync) û [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) wek hevpar tê bikar anîn.

Di bingehê de [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) û [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) tên bikar anîn.

Mişterî li gor RFC 8305 vegeriya hevdem pêk tîne: 200 ms piştî destpêka hole punching ya UDP, bi hemû kandidatên TCP re di heman demê de girêdanê dabîn dike; yê yekem serkeftî qezenc dike. Dema UDP asteng bibe, êdî tevahiya pencereya hole punching li bendê namîne. Ji bo profîla kandidatan pêşî navrûyên makîneya herêmî tên şopandin; heke navnîşana IPv6 ya giştî an ULA tune be, STUN ya v6 tê derbas kirin.

## Bikaranîn û navrû

```rust
//! Nîşan dide ka meriv çawa dîtina portên hevpar, profîla kandidatên dual-stack û barkêşên zelal/veşartî ava dike.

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
    // Portên UDP yên çar-rê û portên guhdarîkirina TCP yên hevpar dike kom
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Ji bo IP-yên ku ji aliyê hevde ve tên dîtin profîla kandidatên hole punching ava dike û lîsteya navnîşanên UDP/TCP derdixe
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Barkêşên zelal an veşartî yên bê-mîhenkirin ku ji bo avakirina girêdanê ya paşerojê tên hilbijartin
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Barkêşên veguhastinê

- `PlainCarrier`: Veguhastina UDP/TCP ya zelal a `HioLink` rasterast bikar tîne.
- `ObfsCarrier`: Ji bo her binrêya UDP/TCP `ObfsLink` sepîne û bi demuxkirina porta hevpar re tê adapte kirin.
- `AeadCarrier`: Barkêşeke AES-256-GCM ya bi araste ye; her du bernameyên kilîtan tenê carekê tên fireh kirin û bi `Rc` re bi hemû soketên hole punching re tên parvekirin.

### Havza portan û profîla kandidatan

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Kanalên hevdem ên v4/v6 yên torê giştî û overlay girê dide û refleksa STUN temam dike.
- `SharedBootPool`: Nexşeyên STUN yên daemonê, dîtina kartên torê yên herêmî û portên guhdarîkirina tê de tên cache kirin; `fetch_refresh` / `apply_refresh` nûvekirina zêdebûyî ya bê-qefle di paşperdeyê de piştgirî dike.
- Nexşekirina portên dergehê torê: Di destpêkê de dergehê torê yê default tê şopandin, li gor RFC 6886 NAT-PMP / RFC 6887 PCP kirayeyên UDP/TCP tên xwestin, di paşperdeyê de li gor dema kirayeyê tên nûve kirin û di dema hilweşandinê de tên berdan. Her daxwaz bi demjimêrekî kurt e; heke dergeh tune be an jî di hawîrdora CI de be, destpêkirin nayê asteng kirin.

### Avakirina girêdanê, muxkirin û roaming

- `boot_client_p2p` / `boot_server_p2p`: Avakirina girêdana dual-stack ya peer-to-peer ya yek-danişîn û yekbûna germ a hole punching di paşperdeyê de.
- `boot_mux_client` / `mux_daemon_spray`: Avakirina girêdanê ya veşartî ya pir-danişîn li ser porta daemonê ya hevpar, spraykirina bi hevrêk a NAT ya simetrîk û vekirina hevdem ya TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Piştî guhertina torê bi porta UDP ya nû şopandin dike û danişînên heyî yên rêyên pirjimar veguhêze.
