# Bualadh nan ùl dà-staigean is stiùiradh slighean iomraidh

Tha `mpath-boot` a' toirt an cùrsa ceangail do na h-app slighe-iomraidh a-mach mar shreath stiùiraidh euslaint: frith-thaisg STUN, bualadh nan ùl aig an aon àm air ceithir slighean (lìonra poblannach is lìonra còmhdach/lìonra a-staigh), farpais UDP, fosgladh aig an aon àm TCP, is sgaoileadh portan nuair a theas a' sgèileadh an lìonra — air a roinn le [msync](https://atomgit.com/net3/mpath/tree/main/msync) is [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Tha an cùl-raon a' cleachdadh [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) is [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

A' leantainn a' chliant, le RFC 8305, fosgladh aig an aon àm: 200 ms às deidh bualadh nan ùl UDP a thòiseachadh, a' deàrrsadh gach ceanglach TCP aig an aon àm, 's an tè a nì soirbheachas a' buannach, is chan eil feitheamh airson uabhal nan ùl nuair a tha UDP air a bhrùghadh. A' sgrùdadh eadar-aghaidhean ionadail an toiseach, a' leum thairis air STUN v6 nuair nach eil IPv6 poblannach no ULA ann.

## Cleachdadh is eadar-aghaidh

```rust
//! Eisimpleir a' togail sealladh portan co-roinnte, pearsa nan ceanglach dà-staigean, is iùil soilleir/sgamhaichte.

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
    // A' cruinneachadh portan UDP ceithir-tràilge co-roinnte is portan lèinte TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // A' togail pearsa nan ceanglach bualadh nan ùl stèidhichte air IP a' chàirde, is a' toirt liosta seòlaidhean UDP/TCP a-mach
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Iùil soilleir no sgamhaichte gun ro-sheirbheachd airson taghadh ceangail san àm ri teachd
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Iùil gluaisid

- `PlainCarrier`: a' cleachdadh gluais UDP/TCP soilleir `HioLink` gu dìreach.
- `ObfsCarrier`: a' cur `ObfsLink` air gach fo-shlighe UDP/TCP, freagarrach airson fuasgladh co-roinnte portan.
- `AeadCarrier`: iùil AES-256-GCM stiùirteach, a' leudachadh dà sgeilead-ùrlair aon uair a-mhàin, air a roinn le `Rc` ris a h-uile soicsead bualadh nan ùl.

### Puil portan is pearsa nan ceanglach

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: a' ceangal slighean v4/v6 aig an aon àm air an lìonra poblannach is an lìonra còmhdach, is a' cur frith-thaisg STUN gu crìch.
- `SharedBootPool`: a' cùlachadh mapa STUN a' bhiùtair-seancha, sealladh cairt-lìonra ionadail is portan lèinte; a' toirt taic do `fetch_refresh` / `apply_refresh` airson ùrachadh còig-ghlan cùl-raon gun lùban.
- Mapadh portan a' ghàis: a' sgrùdadh a' ghàis mu choinneimh aig tòiseachadh, a' faighinn còrag UDP/TCP a rèir RFC 6886 NAT-PMP / RFC 6887 PCP, a' leudachadh anns a' chùl-raon a rèir ùine na còraig agus a' sgaoileadh aig sgrios. Tha gach iarrtas le àm-ghnàthaichte giorra; chan eil gàis no àrainneachd CI a' cur stad air an stiùiradh.

### Ceangal, ath-chleachdadh is sgaoileadh

- `boot_client_p2p` / `boot_server_p2p`: ceangal dà-staigean p2p aon-sheisean is cruinneachadh teth bualadh nan ùl anns a' chùl-raon.
- `boot_mux_client` / `mux_daemon_spray`: ceangal sgamhaichte ioma-sheisean air portan co-roinnte a' bhiùtair-seancha, sprèadhadh co-fhreagarrach NAT simèatrach is fosgladh aig an aon àm TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: às deidh an lìonra atharrachadh, a' sgrùdadh le portan UDP ùr is a' gluais an seisean slighe-iomraidh làithreach.
