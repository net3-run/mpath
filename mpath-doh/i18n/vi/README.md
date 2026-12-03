# Phân giải đệ quy DoH đa nguồn

`mpath-doh` được xây dựng dựa trên [hio](https://atomgit.com/net3/hio) — thời gian chạy bất đồng bộ đơn lõi kiểu sự kiện hoàn thành — để triển khai trình phân giải DoH RFC 8484. Khi khởi động, hệ thống đi kèm sẵn IP bootstrap của các nút mã hóa trong nước (Ali, Tencent, 360) và quốc tế (Cloudflare, Google, Quad9), không cần DNS bản rõ vẫn phân giải đua song song được.

Bên trong dùng lịch điều hành đối xung thích ứng, bộ đệm hữu hạn TTL và bộ lọc nhiễm độc để đảm bảo khả năng dùng và độ trễ; toàn bộ chuỗi không sử dụng `Arc`, khóa hay thao tác nguyên tử.

## Sử dụng và giao diện

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Khởi tạo trình phân giải đua đa nguồn, tích hợp sẵn IP tĩnh của các nút DoH trong nước và quốc tế
    let resolver = DohResolver::new(DohCfg::default());
    // Phân giải song song bản ghi AAAA và A, đồng thời tự động lọc các địa chỉ nhiễm độc hoặc không thuộc vùng công khai
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Khởi tạo trình phân giải

`DohResolver::new` tạo trình phân giải cục bộ luồng dựa trên `DohCfg`. Mỗi upstream gắn kèm một danh sách trắng IP bootstrap độc lập; mặc định ưu tiên nút trong nước và phân tán theo nhóm đa nhà mạng.

### Phương thức phân giải

`resolve_a`, `resolve_aaaa`, `resolve_txt` và `resolve_dual` đều đua bằng phương thức đối xung song song. Khi chạm `NxDomain`, ngữ nghĩa phản hồi phủ định có thẩm quyền được giữ nguyên; `resolve_dual` đồng thời phát query AAAA và A, giảm độ trễ gói đầu khi thiết lập kết nối dual-stack.

### Lọc phản hồi

`is_sane_dns_ip` kiểm tra xem địa chỉ trong phản hồi có thuộc vùng công khai định tuyến toàn cầu hay không, chặn các đoạn riêng, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo cùng các IP hố đen nhiễm độc DNS phổ biến.
