# Đục lỗ dual-stack và boot đa đường

`mpath-boot` tách quy trình thiết lập kết nối của ứng dụng đa đường thành một tầng khởi động độc lập: phản xạ STUN, đục lỗ NAT đồng thời trên bốn kênh mạng công và overlay/LAN, đua UDP, mở đồng thời TCP và roaming đổi cổng khi ngắt mạng, dùng chung cho [msync](https://atomgit.com/net3/mpath/tree/main/msync) và [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Tầng nền sử dụng [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) và [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Client theo RFC 8305 thực hiện fallback đồng thời: sau khi bắt đầu đục lỗ UDP 200 ms thì đồng loạt gọi lên toàn bộ ứng cử viên TCP, ai thành công trước sẽ thắng; khi UDP bị chặn sẽ không chờ hết toàn bộ cửa sổ đục lỗ. Hồ sơ ứng cử viên trước tiên quét giao diện mạng cục bộ, nếu không có IPv6 công hoặc ULA thì bỏ qua STUN v6.

## Sử dụng và giao diện

```rust
//! Demo xây dựng chế độ xem cổng dùng chung, hồ sơ ứng cử viên dual-stack và chất tải plaintext/obfuscated.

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
    // Gom các cổng UDP bốn rail dùng chung và cổng lắng nghe TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Xây dựng hồ sơ ứng cử viên đục lỗ theo IP nhìn thấy được từ đối phương, đồng thời trích xuất danh sách địa chỉ UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Chất tải plaintext hoặc obfuscated không cần cấu hình, dùng cho việc chọn kết nối ở bước sau
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Chất tải truyền tải

- `PlainCarrier`: truyền tải UDP/TCP plaintext trực tiếp qua `HioLink`.
- `ObfsCarrier`: áp `ObfsLink` cho từng đường con UDP/TCP, phù hợp với giải multiplex cổng dùng chung.
- `AeadCarrier`: chất tải AES-256-GCM theo hướng, hai bộ chìa khóa chỉ mở rộng một lần và được chia sẻ cho toàn bộ socket đục lỗ qua `Rc`.

### Hầm cổng và hồ sơ ứng cử viên

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: gắn các kênh v4/v6 đồng thời của mạng công và overlay, hoàn tất phản xạ STUN.
- `SharedBootPool`: đệm ánh xạ STUN của tiến trình nền, chế độ xem NIC cục bộ và cổng lắng nghe; `fetch_refresh` / `apply_refresh` hỗ trợ làm mới tăng phía nền không khóa.
- Ánh xạ cổng gateway: ngay khi khởi động sẽ dò gateway mặc định, theo RFC 6886 NAT-PMP / RFC 6887 PCP xin thuê UDP/TCP, phía nền gia hạn theo chu kỳ thuê và giải phóng khi hủy. Mỗi yêu cầu có timeout ngắn; khi không có gateway hoặc trong môi trường CI sẽ không chặn quá trình khởi động.

### Kết nối, tái sử dụng và roaming

- `boot_client_p2p` / `boot_server_p2p`: thiết lập kết nối dual-stack một phiên đối xứng (P2P) và hội tụ nóng đục lỗ nền.
- `boot_mux_client` / `mux_daemon_spray`: thiết lập kết nối obfuscated đa phiên trên cổng daemon dùng chung, phun phối hợp NAT đối xứng và mở đồng thời TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: sau khi đổi mạng, dùng cổng UDP mới để dò và di chuyển phiên đa đường hiện có.
