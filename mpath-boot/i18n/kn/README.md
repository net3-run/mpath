# ಡ್ಯುಯಲ್-ಸ್ಟ್ಯಾಕ್ ಹೋಲ್ ಪಂಚಿಂಗ್ ಮತ್ತು ಮಲ್ಟಿ-ಪಥ್ ಬೂಟ್‌ಸ್ಟ್ರ್ಯಾಪ್

`mpath-boot` ಮಲ್ಟಿ-ಪಥ್ ಆ್ಯಪ್‌ಗಳ ಸಂಪರ್ಕ ನಿರ್ಮಾಣ ಪ್ರಕ್ರಿಯೆಯನ್ನು ಸ್ವತಂತ್ರ ಬೂಟ್‌ಸ್ಟ್ರ್ಯಾಪ್ ಪದರವಾಗಿ ವಿಭಜಿಸುತ್ತದೆ: STUN ಪ್ರತಿಫಲನ, ಪಬ್ಲಿಕ್ ನೆಟ್‌ವರ್ಕ್ ಮತ್ತು ಓವರ್ಲೇ/ಇಂಟರ್ನೆಟ್ ನಾಲ್ಕು ಚಾನಲ್‌ಗಳ ಏಕಕಾಲಿಕ ಹೋಲ್ ಪಂಚಿಂಗ್, UDP ರೇಸಿಂಗ್, TCP ಸಮಾನಕಾಲೀನ ಓಪನ್ ಮತ್ತು ನೆಟ್‌ವರ್ಕ್ ಕಡಿತದ ಪೋರ್ಟ್-ಬದಲಾವಣೆ ರೋಮಿಂಗ್ — ಇವುಗಳನ್ನು [msync](https://atomgit.com/net3/mpath/tree/main/msync) ಮತ್ತು [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) ಎರಡೂ ಪಂಪ್ ಮಾಡಲು ಒದಗಿಸಲಾಗಿದೆ.

ಹಿನ್ನೆಲೆಯಲ್ಲಿ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ಮತ್ತು [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ಬಳಸಲಾಗುತ್ತದೆ.

ಕ್ಲೈಂಟ್ RFC 8305 ಏಕಕಾಲಿಕ ಫ್ಯಾಲ್‌ಬ್ಯಾಕ್ ಅನುಸರಿಸುತ್ತದೆ: UDP ಹೋಲ್ ಪಂಚಿಂಗ್ ಆರಂಭವಾಗಿದ್ದು 200 ms ನಂತರ ಸೋಲ್ವೆ TCP ಕ್ಯಾಂಡಿಡೇಟ್‌ಗಳಿಗೆ ಒಂದೇ ಸಮಯದಲ್ಲಿ ಡಯಲ್ ಮಾಡಲಾಗುತ್ತದೆ; ಮೊದಲದಲ್ಲೇ ಯಶಸ್ವಿ ಆದದ್ದು ಗೆಳುತ್ತದೆ, UDP ಅಡಚಣೆಗೊಂಡಾಗ ಒಟ್ಟು ಹೋಲ್ ಪಂಚಿಂಗ್ ವಿಂಡೋ ಪೂರ್ಣಗೊಳ್ಳುವವರೆಗೆ ಕಾಯುವುದಿಲ್ಲ. ಕ್ಯಾಂಡಿಡೇಟ್ ಪ್ರೊಫೈಲ್ ಮೊದಲು ಲೋಕಲ್ ಇಂಟರ್ಫೇಸ್‌ಗಳನ್ನು ಸ್ಕ್ಯಾನ್ ಮಾಡುತ್ತದೆ; ಪಬ್ಲಿಕ್ ಅಥವಾ ULA IPv6 ಇಲ್ಲದಿದ್ದರೆ v6 STUN ತಪ್ಪಿಸಿಕೊಳ್ಳುತ್ತದೆ.

## ಬಳಕೆ ಮತ್ತು ಇಂಟರ್ಫೇಸ್

```rust
//! ಷೇರ್‌ಡ್ ಪೋರ್ಟ್ ವ್ಯೂ, ಡ್ಯುಯಲ್-ಸ್ಟ್ಯಾಕ್ ಕ್ಯಾಂಡಿಡೇಟ್ ಪ್ರೊಫೈಲ್ ಮತ್ತು ಪ್ಲೇನ್/ಕನ್ಫ್ಯೂಜ್ಡ್ ಕ್ಯಾರಿಯರ್ ರಚನೆ ಪ್ರದರ್ಶಿಸುತ್ತದೆ.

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
    // ಷೇರ್‌ಡ್ ನಾಲ್ಕು UDP ಪೋರ್ಟ್‌ಗಳು ಮತ್ತು TCP ಲಿಸ್ಟ್‌ನಿಂಗ್ ಪೋರ್ಟ್‌ಗಳನ್ನು ಸಂಗ್ರಹಿಸಲಾಗುತ್ತದೆ
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // ಇನ್ನೊಂದು ಪಾರ್ಟಿಯ ದೃಶ್ಯೀಕರಿಸಬಹುದಾದ IP ಆಧಾರಿತ ಹೋಲ್ ಪಂಚ್ ಕ್ಯಾಂಡಿಡೇಟ್ ಪ್ರೊಫೈಲ್ ನಿರ್ಮಿಸಿ, UDP/TCP ಲಿಸ್ಟ್ ಪಟ್ಟಿಗಳನ್ನು ಆಯ್ಕೆ ಮಾಡಲಾಗುತ್ತದೆ
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // ಮುಂದಿನ ಸಂಪರ್ಕ ನಿರ್ಮಾಣ ಆಯ್ಕೆಗೆ ಬಳಸಲು ಖಾತೆ ಇಲ್ಲದ ಪ್ಲೇನ್ ಅಥವಾ ಕನ್ಫ್ಯೂಜ್ಡ್ ಕ್ಯಾರಿಯರ್
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ಸಂವಹನ ಕ್ಯಾರಿಯರ್

- `PlainCarrier`: `HioLink` ನ ಪ್ಲೇನ್ UDP/TCP ಸಂವಹನವನ್ನು ನೇರವಾಗಿ ಬಳಸುತ್ತದೆ.
- `ObfsCarrier`: ಪ್ರತಿ UDP/TCP ಸಬ್‌ಪಥಕ್ಕೆ `ObfsLink` ಅನ್ವಯಿಸುತ್ತದೆ, ಷೇರ್‌ಡ್ ಪೋರ್ಟ್ ಡೀಮಲ್ಟಿಪ್ಲೆಕ್ಸಿಂಗ್‌ಗೆ ಒಪ್ಪಿಸಿಕೊಳ್ಳುತ್ತದೆ.
- `AeadCarrier`: ದಿಕ್ಕು-ನಿರ್ಧಾರಿತ AES-256-GCM ಕ್ಯಾರಿಯರ್, ಎರಡು ಕೀ ಶ್ಯೂಲ್ಡಿಂಗ್‌ಗಳು ಒಂದೇ ಬಾರಿ ವಿಸ್ತರಿಸಲ್ಪಡುತ್ತವೆ ಮತ್ತು `Rc` ಮೂಲಕ ಎಲ್ಲಾ ಹೋಲ್ ಪಂಚಿಂಗ್ ಸಾಕೆಟ್‌ಗಳಿಗೆ ಪಂಪ್ ಮಾಡಲ್ಪಡುತ್ತವೆ.

### ಪೋರ್ಟ್ ಫೂಲ್ ಮತ್ತು ಕ್ಯಾಂಡಿಡೇಟ್ ಪ್ರೊಫೈಲ್

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: ಪಬ್ಲಿಕ್ ಮತ್ತು ಓವರ್ಲೇಯ v4/v6 ಏಕಕಾಲಿಕ ಚಾನಲ್‌ಗಳನ್ನು ಬೈಂడ్ ಮಾಡುತ್ತದೆ ಮತ್ತು STUN ಪ್ರತಿಫಲನ ಪೂರ್ಣಗೊಳಿಸುತ್ತದೆ.
- `SharedBootPool`: ಡೀಮನ್‌ನ STUN ಮ್ಯಾಪ್ಪಿಂಗ್, ಲೋಕಲ್ ನೆಟ್‌ವರ್ಕ್-ಕಾರ್ಡ್ ವ್ಯೂ ಮತ್ತು ಲಿಸ್ಟ್‌ನಿಂಗ್ ಪೋರ್ಟ್‌ಗಳನ್ನು ಕ್ಯಾಶ್ ಮಾಡುತ್ತದೆ; `fetch_refresh` / `apply_refresh` ಲಾಕ್-ಮುಕ್ತ ಬ್ಯಾಕ್‌ಗ್ರೌಂಡ್ ಆಗ್‌ಮೆಂಟಲ್ ರಿಫ್ರೆಶ್ ಬೆಂಬಲಿಸುತ್ತದೆ.
- ಗೇಟ್‌ವೇ ಪೋರ್ಟ್ ಮ್ಯಾಪ್ಪಿಂಗ್: ಆರಂಭದಲ್ಲಿ ಡಿಫಾಲ್ಟ್ ಗೇಟ್‌ವೇ ಅನ್ನು ಪತ್ತೆ ಮಾಡಲಾಗುತ್ತದೆ, RFC 6886 NAT-PMP / RFC 6887 PCP ಮೂಲಕ UDP/TCP ಲೀಸ್ ಅರ್ಜಿ ಮಾಡಲಾಗುತ್ತದೆ, ಬ್ಯಾಕ್‌ಗ್ರೌಂಡ್‌ನಲ್ಲಿ ಲೀಸ್ ಅವಧಿ ಪ್ರಕಾರ ನವೀಕರಿಸಲಾಗುತ್ತದೆ ಮತ್ತು ಡಿಸ್ಟ್ರಕ್ಟರ್ ಸಂದರ್ಭದಲ್ಲಿ ಬಿಡುಗಡೆ ಮಾಡಲಾಗುತ್ತದೆ. ಪ್ರತಿ ಅರ್ಜಿಗೆ ಸಣ್ಣ ಟೈಮ್‌ಔಟ್ ಇರುತ್ತದೆ; ಗೇಟ್‌ವೇ ಇಲ್ಲದ ಅಥವಾ CI ಪರಿಸರದಲ್ಲಿ ಬೂಟ್‌ಸ್ಟ್ರ್ಯಾಪ್ ಅಡ್ಡಗಟ್ಟುವುದಿಲ್ಲ.

### ಸಂಪರ್ಕ ನಿರ್ಮಾಣ, ಪುನರ್ಬಳಕೆ ಮತ್ತು ರೋಮಿಂಗ್

- `boot_client_p2p` / `boot_server_p2p`: ಏಕ-ಸೆಷನ್ ಪಿಂಟ್-ಟು-ಪಿಂಟ್ ಡ್ಯುಯಲ್-ಸ್ಟ್ಯಾಕ್ ಸಂಪರ್ಕ ನಿರ್ಮಾಣ ಮತ್ತು ಹಿನ್ನೆಲೆ ಹೋಲ್ ಪಂಚಿಂಗ್ ಹಾಟ್ ಜೋಡಣೆ.
- `boot_mux_client` / `mux_daemon_spray`: ಷೇರ್‌ಡ್ ಡೀಮನ್ ಪೋರ್ಟ್‌ನಲ್ಲಿ ಮಲ್ಟಿ-ಸೆಷನ್ ಕನ್ಫ್ಯೂಜ್ಡ್ ಸಂಪರ್ಕ ನಿರ್ಮಾಣ, ಸಮ್ಮಿತೀಯ NAT ಸಹಯೋಗದ ಸ್ಪ್ರೇ ಮತ್ತು TCP ಸಮಾನಕಾಲೀನ ಓಪನ್ (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: ನೆಟ್‌ವರ್ಕ್ ಬದಲಾವಣೆಯ ನಂತರ ಹೊಸ UDP ಪೋರ್ಟ್‌ನಿಂದ ಪತ್ತೆ ಮಾಡಿ ಅಸ್ತಿತ್ವದಲ್ಲಿರುವ ಮಲ್ಟಿ-ಪಥ್ ಸೆಷನ್‌ಗಳನ್ನು ಸರಿಸಲಾಗುತ್ತದೆ.
