# Phân loại hành vi NAT và mã hóa/giải mã STUN

`mpath-nat` là thư viện xác định NAT không có I/O: tổng hợp các địa chỉ ánh xạ thu được từ thăm dò STUN thành 9 loại hành vi NAT, đồng thời dựa vào độ lệch cổng để xác định xem NAT đối xứng có thể dự đoán được hay không và có thể đục lỗ trực tiếp hay không.

Cùng crate này còn cung cấp mã hóa/giải mã gói tin liên kết STUN theo RFC 5389, phân tích gói tin ánh xạ cổng NAT-PMP và PCP, cũng như EWMA và tính toán độ trễ bù trừ để tái sử dụng cho thăm dò đồng thời.

## Sử dụng và giao diện

```rust
//! Minh họa mã hóa/giải mã gói tin liên kết STUN và phân loại hành vi NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // Mã hóa yêu cầu và đọc lại, xác minh FINGERPRINT và các trường khớp nhau
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Xây
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // Xác định hành vi NAT dựa trên kết quả quan sát: ánh xạ không đổi và không nhận được phản hồi đổi IP/cổng
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

Mã nguồn đầy đủ xem tại [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enum 9 giá trị, tuân theo RFC 5780 và NAT đối xứng có bước nhảy có thể dự đoán:

- `OpenInternet`: địa chỉ công cộng của máy cục bộ trùng với địa chỉ ánh xạ.
- `NoPat`: IP công cộng, nhưng cổng bị ghi đè theo tỷ lệ 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT hình nón có ánh xạ không phụ thuộc điểm cuối, khác nhau ở điều kiện lọc gói đến.
- `Symmetric`: cổng ánh xạ thay đổi theo địa chỉ đích, độ lệch không thể dự đoán.
- `SymUdpFirewall`: chỉ cho phép đến đích đã có ghi nhận gửi đi, bản thân ánh xạ không thay đổi theo đích.
- `SymmetricEasyInc`, `SymmetricEasyDec`: cổng tăng theo bước nhảy dương/âm cố định, có thể dự đoán và dùng để phun cổng.

Hàm phụ trợ xác định: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Tuần tự hóa dùng `as_u8` / `from_u8`, triển khai `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` nhận toàn bộ quan sát thô của một lần thăm dò:

- `local_addr`: địa chỉ liên kết cục bộ.
- `mapped_primary`: địa chỉ bên ngoài do điểm cuối STUN chính báo cáo.
- `mapped_other`: ánh xạ nhận được khi socket cục bộ cùng đó yêu cầu điểm cuối STUN thứ hai.
- `mapped_stun_li`: nhiều ánh xạ STUN độc lập được ghi lại theo thứ tự truy vấn.
- `recv_change_ip_port`, `recv_change_port`: gói phản hồi đổi IP/đổi cổng theo RFC 5780 có đến hay không.
- `port_sample_li`: các cổng ánh xạ từ nhiều lần liên kết theo thứ tự, dùng để suy ra bước nhảy.

`NatClassifier::classify(&input)` trả về `NatReport { nat, mapped, stride }`. `stride` là bước nhảy cổng suy được, bằng 0 nếu không thể suy ra.

### Gói tin STUN

`StunReq` biểu thị Binding Request, gồm trường `tx_id` 12 byte, `change_ip`, `change_port` và `add_fingerprint`. `encode_to(&mut buf)` ghi gói tin và trả về độ dài, `decode_from(pkt)` kiểm tra magic cookie và FINGERPRINT. `StunResp` mang hai điểm cuối tùy chọn `mapped` và `other`, giao diện mã hóa/giải mã giống nhau.

### Ánh xạ cổng

- `MapRequest` + `MapProtocol`: `encode_natpmp` tạo yêu cầu NAT-PMP, `encode_pcp` tạo yêu cầu PCP.
- `decode_natpmp_map` / `decode_pcp_map`: phân tích phản hồi, nhận `MapLease` hoặc `PcpMapResponse`.
- `renew_after_sec`: cho thời điểm gia hạn theo thời hạn thuê.

### Ước tính độ trễ

`EwmaRtt` dùng `record_ok(rtt_us)` gộp mẫu thành công (alpha = 1/4), `record_fail(now_ns)` lùi theo hàm mũ vào pha làm nguội, `in_cooldown` kiểm tra có đang trong pha làm nguội không.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` lấy p75 của RTT nhân 1.5, kẹp trong khoảng cho trước, dùng làm độ trễ bù trừ cho yêu cầu đồng thời; khi không có mẫu thì trả về `fallback`.

### Các crate liên quan

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): đọc/ghi nhị phân và `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): sử dụng kết quả phân loại để chọn chiến lược đục lỗ.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): mô phỏng NAT gateway 9 trạng thái.
