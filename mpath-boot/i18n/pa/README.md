# ਡੂਅਲ-ਸਟੈਕ ਹੋਲ-ਪੰਚਿੰਗ ਅਤੇ ਮਲਟੀਪਾਥ ਬੂਟਸਟ੍ਰੈਪਿੰਗ

`mpath-boot` ਮਲਟੀਪਾਥ ਐਪਲੀਕੇਸ਼ਨਾਂ ਦੀ ਕਨੈਕਸ਼ਨ-ਸਥਾਪਨਾ ਪ੍ਰਕਿਰਿਆ ਨੂੰ ਇੱਕ ਸੁਤੰਤਰ ਬੂਟਸਟ੍ਰੈਪ ਪਰਤ ਵਜੋਂ ਵੱਖ ਕਰਦਾ ਹੈ: STUN ਰਿਫਲੈਕਸ਼ਨ, ਪਬਲਿਕ ਨੈੱਟਵਰਕ ਅਤੇ ਓਵਰਲੇ/ਇੰਟਰਾਨੈੱਟ ਦੇ ਚਾਰ ਚੈਨਲਾਂ 'ਤੇ ਸਮਾਂਤਰ ਹੋਲ-ਪੰਚਿੰਗ, UDP ਰੇਸਿੰਗ, TCP ਸਾਇਮਲਟੇਨਿਅਸ ਓਪਨ ਅਤੇ ਨੈੱਟਵਰਕ ਟੁੱਟਣ 'ਤੇ ਪੋਰਟ ਬਦਲ ਕੇ ਰੋਮਿੰਗ; ਇਸ ਨੂੰ [msync](https://atomgit.com/net3/mpath/tree/main/msync) ਅਤੇ [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) ਸਾਂਝੇ ਤੌਰ 'ਤੇ ਵਰਤਦੇ ਹਨ।

ਅੰਦਰੂਨੀ ਪੱਧਰ 'ਤੇ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ਅਤੇ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ਵਰਤੇ ਜਾਂਦੇ ਹਨ।

ਕਲਾਇੰਟ RFC 8305 ਮੁਤਾਬਕ ਸਮਾਂਤਰ ਫਾਲਬੈਕ ਕਰਦਾ ਹੈ: UDP ਹੋਲ-ਪੰਚਿੰਗ ਸ਼ੁਰੂ ਹੋਣ ਤੋਂ 200 ms ਬਾਅਦ ਸਾਰੇ TCP ਉਮੀਦਵਾਰਾਂ ਨੂੰ ਇਕੱਠੇ ਡਾਇਲ ਕਰਦਾ ਹੈ, ਪਹਿਲਾਂ ਸਫਲ ਹੋਣ ਵਾਲਾ ਜਿੱਤਦਾ ਹੈ, ਅਤੇ UDP ਰੋਕੇ ਜਾਣ 'ਤੇ ਹੁਣ ਪੂਰੀ ਹੋਲ-ਪੰਚਿੰਗ ਵਿੰਡੋ ਦੀ ਉਡੀਕ ਨਹੀਂ ਕੀਤੀ ਜਾਂਦੀ। ਉਮੀਦਵਾਰ ਪ੍ਰੋਫ਼ਾਈਲ ਲਈ ਪਹਿਲਾਂ ਲੋਕਲ ਇੰਟਰਫ਼ੇਸ ਸਕੈਨ ਕੀਤੇ ਜਾਂਦੇ ਹਨ; ਪਬਲਿਕ ਜਾਂ ULA IPv6 ਨਾ ਹੋਵੇ ਤਾਂ v6 STUN ਛੱਡ ਦਿੱਤਾ ਜਾਂਦਾ ਹੈ।

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫ਼ੇਸ

```rust
//! ਸਾਂਝੇ ਪੋਰਟ ਵਿਊ, ਡੂਅਲ-ਸਟੈਕ ਉਮੀਦਵਾਰ ਪ੍ਰੋਫ਼ਾਈਲ ਅਤੇ ਪਲੇਨਟੈਕਸਟ/ਓਬਫਸਕੇਟਡ ਕੈਰੀਅਰ ਬਣਾਉਣ ਦਾ ਪ੍ਰਦਰਸ਼ਨ।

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
    // ਸਾਂਝੇ ਵਰਤੇ ਜਾਂਦੇ ਚਾਰ-ਲੇਨ UDP ਪੋਰਟਾਂ ਅਤੇ TCP ਲਿਸਨਿੰਗ ਪੋਰਟ ਦਾ ਸੰਕਲਨ
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // ਪੀਅਰ ਨੂੰ ਦਿਖਾਈ ਦੇਣ ਵਾਲੇ IP ਲਈ ਹੋਲ-ਪੰਚਿੰਗ ਉਮੀਦਵਾਰ ਪ੍ਰੋਫ਼ਾਈਲ ਬਣਾਓ, ਅਤੇ UDP/TCP ਪਤਾ ਸੂਚੀਆਂ ਕੱਢੋ
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // ਬਾਅਦ ਦੀ ਕਨੈਕਸ਼ਨ-ਸਥਾਪਨਾ ਲਈ ਚੁਣੇ ਜਾਣ ਵਾਲੇ ਜ਼ੀਰੋ-ਕੌਂਫਿਗਰੇਸ਼ਨ ਪਲੇਨਟੈਕਸਟ ਜਾਂ ਓਬਫਸਕੇਟਡ ਕੈਰੀਅਰ
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ਟ੍ਰਾਂਸਪੋਰਟ ਕੈਰੀਅਰ

- `PlainCarrier`: ਸਿੱਧੇ `HioLink` ਦੇ ਪਲੇਨਟੈਕਸਟ UDP/TCP ਟ੍ਰਾਂਸਪੋਰਟ ਦੀ ਵਰਤੋਂ ਕਰਦਾ ਹੈ।
- `ObfsCarrier`: ਹਰੇਕ UDP/TCP ਸਬਪਾਥ ਨੂੰ `ObfsLink` ਨਾਲ ਲਪੇਟਦਾ ਹੈ, ਤਾਂ ਜੋ ਸਾਂਝੇ-ਪੋਰਟ ਡੀਮਲਟੀਪਲੈਕਸਿੰਗ ਨਾਲ ਅਨੁਕੂਲ ਹੋਵੇ।
- `AeadCarrier`: ਦਿਸ਼ਾ-ਆਧਾਰਿਤ AES-256-GCM ਕੈਰੀਅਰ; ਦੋਵੇਂ ਕੁੰਜੀ-ਸ਼ੈਡਿਊਲ ਸਿਰਫ਼ ਇੱਕ ਵਾਰ ਵਿਸਤਾਰਿਤ ਕੀਤੇ ਜਾਂਦੇ ਹਨ ਅਤੇ `Rc` ਰਾਹੀਂ ਸਾਰੇ ਹੋਲ-ਪੰਚਿੰਗ ਸਾਕਟਾਂ ਨਾਲ ਸਾਂਝੇ ਕੀਤੇ ਜਾਂਦੇ ਹਨ।

### ਪੋਰਟ ਪੂਲ ਅਤੇ ਉਮੀਦਵਾਰ ਪ੍ਰੋਫ਼ਾਈਲ

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: ਪਬਲਿਕ ਅਤੇ ਓਵਰਲੇ ਨੈੱਟਵਰਕਾਂ ਦੇ v4/v6 ਸਮਾਂਤਰ ਚੈਨਲ ਬਾਈਂਡ ਕਰਦੇ ਹਨ, ਅਤੇ STUN ਰਿਫਲੈਕਸ਼ਨ ਪੂਰਾ ਕਰਦੇ ਹਨ।
- `SharedBootPool`: ਡੀਮਨ ਦੀ STUN ਮੈਪਿੰਗ, ਲੋਕਲ ਨੈੱਟਵਰਕ-ਕਾਰਡ ਵਿਊ ਅਤੇ ਲਿਸਨਿੰਗ ਪੋਰਟਾਂ ਕੈਸ਼ ਕਰਦਾ ਹੈ; `fetch_refresh` / `apply_refresh` ਲੌਕ-ਰਹਿਤ ਬੈਕਗ੍ਰਾਊਂਡ ਵਾਧਾਤਮਕ ਰਿਫ਼ਰੈਸ਼ ਦਾ ਸਮਰਥਨ ਕਰਦੇ ਹਨ।
- ਗੇਟਵੇ ਪੋਰਟ ਮੈਪਿੰਗ: ਸ਼ੁਰੂਆਤ 'ਤੇ ਹੀ ਡਿਫ਼ਾਲਟ ਗੇਟਵੇ ਖੋਜਦਾ ਹੈ, RFC 6886 NAT-PMP / RFC 6887 PCP ਮੁਤਾਬਕ UDP/TCP ਲੀਜ਼ਾਂ ਦੀ ਬੇਨਤੀ ਕਰਦਾ ਹੈ, ਬੈਕਗ੍ਰਾਊਂਡ ਵਿੱਚ ਲੀਜ਼-ਮਿਆਦ ਮੁਤਾਬਕ ਨਵੀਨੀਕਰਨ ਕਰਦਾ ਹੈ ਅਤੇ ਡਿਸਟ੍ਰਕਸ਼ਨ ਸਮੇਂ ਰਿਲੀਜ਼ ਕਰਦਾ ਹੈ। ਹਰ ਬੇਨਤੀ ਨਾਲ ਛੋਟਾ ਟਾਈਮਆਉਟ ਹੁੰਦਾ ਹੈ; ਗੇਟਵੇ ਨਾ ਹੋਵੇ ਜਾਂ CI ਵਾਤਾਵਰਣ ਹੋਵੇ, ਤਾਂ ਵੀ ਬੂਟਸਟ੍ਰੈਪ ਬਲੌਕ ਨਹੀਂ ਹੁੰਦਾ।

### ਕਨੈਕਸ਼ਨ-ਸਥਾਪਨਾ, ਮਲਟੀਪਲੈਕਸਿੰਗ ਅਤੇ ਰੋਮਿੰਗ

- `boot_client_p2p` / `boot_server_p2p`: ਸਿੰਗਲ-ਸੈਸ਼ਨ ਪੀਅਰ-ਟੂ-ਪੀਅਰ ਡੂਅਲ-ਸਟੈਕ ਕਨੈਕਸ਼ਨ-ਸਥਾਪਨਾ ਅਤੇ ਬੈਕਗ੍ਰਾਊਂਡ ਹੋਲ-ਪੰਚਿੰਗ ਦੀ ਹੌਟ ਕਨਵਰਜੈਂਸ।
- `boot_mux_client` / `mux_daemon_spray`: ਸਾਂਝੇ ਡੀਮਨ ਪੋਰਟ 'ਤੇ ਮਲਟੀ-ਸੈਸ਼ਨ ਓਬਫਸਕੇਟਡ ਕਨੈਕਸ਼ਨ-ਸਥਾਪਨਾ, ਸਿਮੈਟ੍ਰਿਕ NAT ਲਈ ਤਾਲਮੇਲ-ਆਧਾਰਿਤ ਸਪ੍ਰੇ ਅਤੇ TCP ਸਾਇਮਲਟੇਨਿਅਸ ਓਪਨ (`obfs_tcp_sim_open`)।
- `roam_obfs_udp`: ਨੈੱਟਵਰਕ ਬਦਲਣ ਤੋਂ ਬਾਅਦ ਨਵੇਂ UDP ਪੋਰਟ ਨਾਲ ਪ੍ਰੋਬ ਕਰਦਾ ਹੈ ਅਤੇ ਮੌਜੂਦਾ ਮਲਟੀਪਾਥ ਸੈਸ਼ਨ ਮਾਈਗ੍ਰੇਟ ਕਰਦਾ ਹੈ।
