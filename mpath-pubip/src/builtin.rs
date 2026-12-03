use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// Static STUN server entry carrying verified bootstrap IP literals so STUN probing
/// succeeds immediately even before DNS completes.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinStunSpec {
  pub host: &'static str,
  pub port: u16,
  pub addr: SocketAddr,
  pub group_id: u16,
  pub is_cn: bool,
}

/// Static BitTorrent Mainline DHT bootstrap node carrying verified IP literals.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinDhtSpec {
  pub host: &'static str,
  pub addr: SocketAddr,
  pub group_id: u16,
}

const fn sa4(a: u8, b: u8, c: u8, d: u8, port: u16) -> SocketAddr {
  SocketAddr::new(IpAddr::V4(Ipv4Addr::new(a, b, c, d)), port)
}

const fn sa6(seg: [u16; 8], port: u16) -> SocketAddr {
  SocketAddr::new(
    IpAddr::V6(Ipv6Addr::new(
      seg[0], seg[1], seg[2], seg[3], seg[4], seg[5], seg[6], seg[7],
    )),
    port,
  )
}

/// Empirically verified public IPv4 UDP STUN servers (China domestic + global).
pub const BUILTIN_STUN_V4_LI: &[BuiltinStunSpec] = &[
  BuiltinStunSpec {
    host: "stun.chat.bilibili.com",
    port: 3478,
    addr: sa4(106, 12, 251, 31, 3478),
    group_id: 101,
    is_cn: true,
  },
  BuiltinStunSpec {
    host: "stun.hitv.com",
    port: 3478,
    addr: sa4(120, 132, 47, 27, 3478),
    group_id: 102,
    is_cn: true,
  },
  BuiltinStunSpec {
    host: "stun.easytier.cn",
    port: 8489,
    addr: sa4(211, 159, 178, 231, 8489),
    group_id: 103,
    is_cn: true,
  },
  BuiltinStunSpec {
    host: "stun.miwifi.com",
    port: 3478,
    addr: sa4(111, 206, 174, 2, 3478),
    group_id: 104,
    is_cn: true,
  },
  BuiltinStunSpec {
    host: "stun.225284.xyz",
    port: 3478,
    addr: sa4(43, 228, 79, 100, 3478),
    group_id: 105,
    is_cn: true,
  },
  BuiltinStunSpec {
    host: "stun.douyucdn.cn",
    port: 18000,
    addr: sa4(36, 150, 57, 249, 18000),
    group_id: 106,
    is_cn: true,
  },
  BuiltinStunSpec {
    host: "stun.cloudflare.com",
    port: 3478,
    addr: sa4(162, 159, 207, 0, 3478),
    group_id: 107,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "global.stun.twilio.com",
    port: 3478,
    addr: sa4(54, 244, 51, 245, 3478),
    group_id: 108,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.sonetel.com",
    port: 3478,
    addr: sa4(52, 24, 174, 49, 3478),
    group_id: 109,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.l.google.com",
    port: 19302,
    addr: sa4(74, 125, 250, 129, 19302),
    group_id: 110,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.voip.blackberry.com",
    port: 3478,
    addr: sa4(20, 15, 169, 6, 3478),
    group_id: 111,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.nextcloud.com",
    port: 3478,
    addr: sa4(46, 225, 95, 169, 3478),
    group_id: 112,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.hot-chilli.net",
    port: 3478,
    addr: sa4(144, 76, 136, 87, 3478),
    group_id: 113,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.freeswitch.org",
    port: 3478,
    addr: sa4(147, 182, 188, 245, 3478),
    group_id: 114,
    is_cn: false,
  },
];

/// Empirically verified public IPv6 UDP STUN servers (China domestic + global).
pub const BUILTIN_STUN_V6_LI: &[BuiltinStunSpec] = &[
  BuiltinStunSpec {
    host: "stun.225284.xyz",
    port: 3478,
    addr: sa6(
      [0x240e, 0x094c, 0, 0x062e, 0x0215, 0x5dff, 0xfe51, 0x51b5],
      3478,
    ),
    group_id: 201,
    is_cn: true,
  },
  BuiltinStunSpec {
    host: "stun-v6.easytier.cn",
    port: 8489,
    addr: sa6(
      [0x2402, 0x4e00, 0xc054, 0xd400, 0x687c, 0x1516, 0xc4d6, 0],
      8489,
    ),
    group_id: 202,
    is_cn: true,
  },
  BuiltinStunSpec {
    host: "stun.cloudflare.com",
    port: 3478,
    addr: sa6([0x2606, 0x4700, 0x0049, 0, 0, 0, 0, 0], 3478),
    group_id: 203,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.l.google.com",
    port: 19302,
    addr: sa6([0x2001, 0x4860, 0x4864, 5, 0x8000, 0, 0, 1], 19302),
    group_id: 204,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.nextcloud.com",
    port: 3478,
    addr: sa6([0x2a01, 0x04f8, 0x1c1e, 0xd769, 0, 0, 0, 1], 3478),
    group_id: 205,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.nextcloud.com",
    port: 443,
    addr: sa6([0x2a01, 0x04f8, 0x1c1e, 0xd769, 0, 0, 0, 1], 443),
    group_id: 205,
    is_cn: false,
  },
  BuiltinStunSpec {
    host: "stun.hot-chilli.net",
    port: 3478,
    addr: sa6([0x2a01, 0x04f8, 0x0200, 0x1053, 0, 0, 0, 2], 3478),
    group_id: 206,
    is_cn: false,
  },
];

/// Dynamic STUN TXT discovery records compatible with EasyTier's public STUN pool.
pub const EASYTIER_TXT_V4: &str = "stun.easytier.cn";
pub const EASYTIER_TXT_V6: &str = "stun-v6.easytier.cn";

/// Public BitTorrent Mainline DHT bootstrap hostnames (resolved via DoH).
pub const DHT_BOOTSTRAP_HOST_LI: &[(&str, u16, u16)] = &[
  ("dht.transmissionbt.com", 6881, 301),
  ("dht.libtorrent.org", 25401, 302),
  ("router.bittorrent.com", 6881, 303),
];

/// Baked-in BitTorrent Mainline DHT bootstrap nodes supporting BEP 32 & BEP 42 `"ip"`.
pub const BUILTIN_DHT_SEED_LI: &[BuiltinDhtSpec] = &[
  BuiltinDhtSpec {
    host: "dht.libtorrent.org",
    addr: sa6([0x2a02, 0x0752, 0, 0x0018, 0, 0, 0, 0x0128], 25401),
    group_id: 302,
  },
  BuiltinDhtSpec {
    host: "dht.libtorrent.org",
    addr: sa4(185, 157, 221, 247, 25401),
    group_id: 302,
  },
  BuiltinDhtSpec {
    host: "dht.transmissionbt.com",
    addr: sa6([0x2001, 0x41d0, 0x0203, 0x4cca, 5, 0, 0, 0], 6881),
    group_id: 301,
  },
  BuiltinDhtSpec {
    host: "dht.transmissionbt.com",
    addr: sa4(87, 98, 162, 88, 6881),
    group_id: 301,
  },
  BuiltinDhtSpec {
    host: "dht.transmissionbt.com",
    addr: sa4(212, 129, 33, 59, 6881),
    group_id: 301,
  },
  BuiltinDhtSpec {
    host: "router.bittorrent.com",
    addr: sa4(52, 204, 46, 16, 6881),
    group_id: 303,
  },
];

/// China university open-source mirrors + Ubuntu fallback serving `.iso.torrent` files
/// for cold-starting domestic IPv6 Mainline DHT discovery via BT `PORT` handshakes.
pub const BUILTIN_CN_MIRROR_TORRENT_INDEX_LI: &[&str] = &[
  "https://mirrors.tuna.tsinghua.edu.cn/ubuntu-releases/24.04/",
  "https://mirrors.ustc.edu.cn/ubuntu-releases/24.04/",
  "https://releases.ubuntu.com/24.04/",
];
