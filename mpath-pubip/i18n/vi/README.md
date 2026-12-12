# Thăm dò địa chỉ công cộng hai lớp và cấu trúc liên kết mạng

`mpath-pubip` cung cấp thăm dò bất đồng bộ địa chỉ IPv4 / IPv6 công cộng hai lớp cho xuyên NAT đa đường, phân loại hành vi STUN đa nguồn, khởi động lạnh DHT Mainline IPv6 BitTorrent và lắng nghe kết nối lại khi mất kết nối đa nền tảng.

Nó tách biệt địa chỉ công cộng của cổng mạng vật lý, địa chỉ ảo của mạng bao phủ và địa chỉ riêng của mạng cục bộ: việc phát hiện địa chỉ công cộng được bỏ phiếu đồng thuận theo số lượng tối thiểu bởi nhiều nhà cung cấp thuộc các ASN khác nhau, nhằm ngăn một nút đơn lẻ giả mạo; mạng bao phủ tự động nhận dạng Tailscale / WireGuard / ZeroTier, đồng thời loại trừ `docker`, `clash` và `198.18.0.0/15`.

## Sử dụng và giao diện

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Khởi động dịch vụ nền lắng nghe thay đổi địa chỉ công cộng và mạng hệ thống
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Chờ lần thăm dò STUN hai lớp và BT DHT đầu tiên đạt được sự đồng thuận theo số lượng tối thiểu
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

Dịch vụ thăm dò hai lớp và duy trì hoạt động chạy trong vòng lặp sự kiện `hio`:

- IPv4 và IPv6 thăm dò song song độc lập, khi một lớp không khả dụng sẽ không gây tắc nghẽn cho lớp còn lại;
- Bộ đua đối kháng dựa trên EWMA RTT và làm nguội theo hàm mũ, bỏ phiếu theo nhóm nhà cung cấp (`ConsensusTally`);
- Tích hợp `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` và cơ chế thăm dò dự phòng đa nền tảng), sau khi cổng mạng hoặc định tuyến thay đổi sẽ kích hoạt làm mới qua cửa sổ chống rung.

### `DhtProber` và khởi động lạnh từ bản sao

Thông qua [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), ưu tiên truy vấn bản ghi AAAA của các nút gốc BitTorrent bằng DoH của Alibaba, Tencent, v.v., đồng thời gửi yêu cầu BEP 32 / BEP 42 kèm `"want": ["n4", "n6"]`. Khi cần, tải xuống tệp `.torrent` chính thức của Ubuntu từ các bản sao của TUNA Thanh Hoa và Đại học Khoa học và Công nghệ Trung Quốc, thông qua Tracker IPv6 và gói tin BT `PORT` để khởi động lạnh mạng DHT nội địa có độ trễ thấp.

### Đọc ảnh chụp nhanh và sao chép giữa các lõi

`current` cung cấp khả năng đọc ảnh chụp nhanh mới nhất, riêng biệt cho từng luồng và không cấp phát bộ nhớ.

`replica_channel()` tạo kênh SPSC; `add_replica_tx(tx)` gắn bên gửi vào dịch vụ và ngay lập tức đẩy một bản sao của ảnh chụp nhanh hiện tại. `spawn_replica_listener(rx)` khởi động trình lắng nghe bản sao trên lõi worker, cho phép chia sẻ điểm cuối công cộng mà không cần khóa tương trừ hay biến nguyên tử.

`trigger_refresh()` yêu cầu nền ngay lập tức thực hiện một lần thăm dò.

## Các công tắc tính năng

Mặc định không kích hoạt các phụ thuộc nặng, nhờ đó `bbb` và lõi `msync` giữ được dung lượng không TLS:

- `doh`: phân giải DoH theo RFC 8484, đưa vào [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) và ngăn xếp TLS/yêu cầu của `hio`;
- `dht`: mã hóa/giải mã DHT Mainline BitTorrent, kết hợp với `doh` có thể thăm dò trực tuyến;
- `mirror`: khởi động lạnh DHT IPv6 từ bản sao, ngầm bao gồm `doh` và `dht`;
- `netmon`: lắng nghe sự kiện mạng gốc qua Linux `AF_NETLINK` / macOS `PF_ROUTE`, khi không được kích hoạt sẽ chuyển sang cơ chế thăm dò;
- `full`: bao gồm tất cả các tính năng trên.

Phản xạ STUN, quét card mạng cục bộ, bỏ phiếu đồng thuận và các loại cấu hình luôn khả dụng.
