# Điều khiển nghẽn đa đường

Cung cấp điều khiển nghẽn không I/O, không phân bổ, không đối tượng trait cho mỗi đường logic: đầu vào gồm mẫu ACK, mất gói và thời gian chờ, đầu ra gồm cửa sổ, pacing và quyết định gửi. Thời gian do bên gọi truyền vào `Instant`, bộ điều khiển không khởi tạo bộ đếm thời gian.

Nhiều đường trong cùng một kết nối mỗi đường giữ một instance độc lập. Bốn thuật toán được phân phối tĩnh bằng `match`, có thể chuyển tại chỗ khi đang chạy và kế thừa cửa sổ, RTT, byte đang trên đường truyền và trạng thái pacing.

## So sánh hiệu năng

${ ./bench/overview.md }

## Sử dụng và giao diện

```rust
//! Minh họa gửi mẫu ACK và mất gói, tiêu thụ quyết định gửi và chuyển đổi chế độ điều khiển nghẽn tại chỗ.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Tầng truyền tải báo cáo một mẫu ACK đường
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Lồng ghép: tra cứu có thể gửi hay không và giới hạn burst một lần
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Chuyển chế độ tại chỗ khi đang chạy, giữ cửa sổ, RTT, byte đang trên đường và trạng thái pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Sự kiện mất gói khiến cửa sổ Balanced lùi lại
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Khi chuyển lần nữa, kế thừa cửa sổ đã thu hẹp thay vì khởi động chậm lại
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Khởi tạo và chuyển đổi

`Congestion::new(mode, cfg, now)` tạo bộ điều khiển theo chế độ chỉ định, `with_default(cfg, now)` sử dụng `Highspeed`, `new_with_tuning` thêm chỉ định tham số bộ điều khiển tốc độ cao, `from_core` khôi phục từ `CoreState` hiện có.

`switch_mode(mode, now)` thay thế thuật toán tại chỗ và trả về `SwitchEvent`, bao gồm chế độ cũ, chế độ mới và các giá trị kế thừa `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` dùng để truy vấn hoặc chuyển trạng thái nội bộ.

### Đầu vào sự kiện

Các trường của `AckSample` gồm `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` và `delivered_time`; `ack_delay` được trừ khỏi độ trễ hàng đợi. `on_ack` gửi một ACK đơn, `on_ack_with` / `on_ack_rate` có thể kèm thêm mẫu tốc độ.

`persistent` của `LossSample` chỉ ra rằng một chu kỳ phục hồi vẫn chưa khắc phục. `on_loss` gửi sự kiện mất gói, `on_loss_detail(sample, repeat_loss)` dùng `repeat_loss` để đánh dấu gói truyền lại bị mất lần nữa (LADR); mất gói lặp trong thời gian làm mát phục hồi sẽ không giảm cửa sổ thêm.

`on_timeout(now)` xóa byte đang trên đường, hạ cửa sổ xuống giới hạn dưới và dò tìm lại. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` xử lý đánh dấu nghẽn ECN, `refund_spurious_loss(byte)` hoàn lại gói bị mất do nhận nhầm.

### Đăng ký và truy vấn gửi

`on_sent(byte)` đăng ký số byte đưa cho NIC; `on_sent_at(byte, now)` đồng thời ghi lại thời điểm gửi, phục vụ tính toán pacing; `on_overhead_at` đăng ký lượng gửi gồm overhead header.

`decision(now)` trả về `SendDecision`:

- `can_send`: byte đang trên đường có nhỏ hơn cửa sổ không.
- `pacing_delay`: thời gian còn chờ đến khi cửa sổ pacing kế tiếp mở.
- `cwnd`, `inflight`: cửa sổ hiện tại và byte đang trên đường.
- `burst_byte_max`: giới hạn burst một lần, lấy `min(giới hạn cấu hình, cwnd)`; `Smooth` siết thêm xuống 8 KiB. Bên gọi vẫn cần lấy min với MTU đường và dung lượng còn lại của hàng đợi gửi.

`pto()` trả về ước tính thời gian chờ truyền lại, một giây khi không có mẫu; `pacing_wait_for(byte, now)` trả về thời gian cần chờ để gửi số byte chỉ định.

`snapshot()` trả về `CongestionSnapshot`, chứa `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` và `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` cung cấp truy cập nhanh.

### Chế độ

| Chế độ      | Phương pháp                                                                             | Ứng dụng                          |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Ước tính băng thông và RTT tối thiểu, luân phiên ProbeBw và dò ProbeRtt hạ cửa sổ       | Tệp lớn, sao lưu                  |
| `Smooth`    | Dưa độ trễ hàng đợi tiến gần giá trị mục tiêu, định kỳ làm mới RTT nền                  | Cập nhật nền, video, game         |
| `Balanced`  | Khởi động chậm, tăng bậc ba, lùi mất gói theo RFC 9438 (beta = 0.7) và làm mát phục hồi | Mặc định tổng quát                |
| `Fixed`     | Cửa sổ cố định và tốc độ pacing cố định                                                 | Đường giới hạn, kiểm thử tất định |

`Highspeed` kết hợp băng thông giao, gradient độ trễ hàng đợi và độ dốc mất gói để điều chỉnh pacing. Khi độ trễ hàng đợi dưới 10 ms và không tăng, xử lý như mất gói ngẫu nhiên: cửa sổ không đổi, pacing bù đến `băng thông / (1 - tỷ lệ mất)`, giới hạn +25%, mất thật được bù bằng truyền lại có chọn lọc. Khi nhận ra token bucket của ISP cắt gói, khóa tốc độ đo thực; khi giới hạn tốc độ được dỡ, dò theo bậc `2x → 4x → 8x`.

Độ trễ hàng đợi của `Smooth` là `rtt - min_rtt - ack_delay`, khi chưa vượt ngưỡng và mất gói không xấu đi thì bỏ qua bước chia đôi; RTT nền làm mới sau cửa sổ 60 giây. Giới hạn burst một lần cố định 8 KiB.

`Fixed` bỏ qua ảnh hưởng của ACK và mất gói lên cửa sổ, chỉ cập nhật thống kê; instance mới dùng tốc độ cố định trong cấu hình, khi chuyển vào lúc đang chạy thì giữ nguyên tốc độ pacing hiện tại.

### Cấu hình

| Trường               | Giá trị mặc định | Ý nghĩa                               |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte      | Cửa sổ ban đầu                        |
| `min_cwnd`           | 2 400 byte       | Giới hạn dưới của cửa sổ              |
| `max_cwnd`           | 64 MiB           | Giới hạn trên của cửa sổ              |
| `pacing_gain_ppm`    | 1 000 000        | Hệ số gain pacing, đơn vị ppm         |
| `burst_byte_max`     | 64 KiB           | Giới hạn burst một lần                |
| `target_queue_delay` | 10 ms            | Độ trễ hàng đợi mục tiêu của `Smooth` |

Trong chế độ `Fixed`, `pacing_gain_ppm` biểu diễn tốc độ pacing cố định, đơn vị byte/giây, không phải hệ số gain. `sanitized()` sẽ kẹp cửa sổ và độ trễ mục tiêu vào phạm vi hợp lý.

### Mã hóa / giải mã và công cụ số

`CongestionConfig`, `CongestionMode`, `CongestionState` và `CongestionSnapshot` thực hiện `Encode` và `Decode` của [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` mã hóa thành microsecond `u64`, chế độ và trạng thái mã hóa thành `u8`; giá trị enum không xác định trả về lỗi. `SendDecision` và `HighspeedTuning` chỉ dùng cục bộ, không vào định dạng wire.

Mô-đun `num` cung cấp `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, dùng phép toán điểm cố định 64-bit để tránh phép chia 128-bit bằng phần mềm; mô-đun `time` cung cấp `micro`; `MinMax` là bộ lọc cực trị cửa sổ trượt O(1). Khi cần tự ước tính băng thông giao hàng, có thể dùng trực tiếp `DeliveryRateEstimator` cùng `RateSample`, `PktRateState`.

## Chi tiết đánh giá hiệu năng

${ ./bench/detail.md }
