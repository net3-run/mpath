# Kiến trúc truyền dẫn đa đường đa phương tiện

`mpath` là bộ giao thức truyền dẫn đa đường độc lập, hướng tới các nút đa nền tảng có độ trễ cao, tỷ lệ mất gói cao và khả năng xử lý hạn chế; sử dụng `hio` với mô hình điều khiển bất đồng bộ thống nhất hoàn tất/sẵn sàng và pool đệm zero-copy, tách rời việc thiết lập mặt kiểm soát, đục tường NAT, truyền nhận đa phương tiện và kiểm soát nghẽn tắc theo luồng thành một họ crate có thể gắn tháo.

## Ranh giới module và đồ thị phụ thuộc

```mermaid
flowchart TD
  App["Ứng dụng tầng trên hoặc mạng ảo"] --> Boot["mpath-boot (đục tường 4 kênh dual-stack, STUN, khởi động mở đồng thời và tái sử dụng TCP)"]
  Msync["msync (engine đồng bộ tăng phân đa đường và dòng lệnh)"] --> Boot
  Bbb["bbb (trình cuối đa đường yếu mạng đa nền tảng, dự đoán cục bộ và kết nối lại vô cảm)"] --> Boot
  Bbb --> BbbTerm["bbb-term (phân tích VT máy trạng thái thuần, đồng bộ khác biệt và dự đoán cục bộ)"]
  Boot --> Hio["mpath-hio (runtime zero-copy hio, phương tiện UDP/TCP và tầng lắp ráp)"]
  Boot --> Obfs["mpath-obfs (nháo lưu dựa trên ihash và giải multiplexing phiên O(1))"]
  Boot --> Punch["mpath-punch (chiến lược đục tường dual-stack, DualStackProfile và bộ điều phối)"]
  Boot --> PubIp["mpath-pubip (khám phá công cộng dual-stack, BT IPv6 DHT và giám sát mạng)"]
  Boot --> Ssh["mpath-ssh (kênh kiểm soát SSHv2 native hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (phân giải DoH đa nguồn và lọc chống đầu độc)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (máy trạng thái đa đường sans-I/O)"]
  Hio --> Ctl["mpath-ctl (khởi động kiểm soát và tín hiệu thống nhất)"]
  Hio --> Punch
  Hio --> Link["mpath-link (địa chỉ liên kết và AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion và liệt kê tĩnh đa chiến lược)"]

  Sim["mpath-sim (mô phỏng mạng rời rạc publish=false và trung chuyển tái sử dụng)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Điều phối tầng kiểm soát và quy trình đục tường

`mpath-ctl` chỉ phụ thuộc `mpath-codec` và `thiserror`, không gắn kết phân loại NAT, chiến lược đục tường hay mặt dữ liệu. Các loại tín hiệu được cách ly không gian định tuyến qua phong bì tin nhắn thống nhất `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: đàm phán khởi tạo phiên và thông tin meta đa đường
- `0x0100..=0x01FF`: trao đổi hồ sơ năng lực đục tường và điều phối chống va chạm hai đầu
- `0x0200..=0x02FF`: tín hiệu đục tường phối hợp đa cổng Cone UDP
- `0x0300..=0x03FF`: tín hiệu dự đoán cổng NAT đối xứng và quét tần đục tường
- `0x0400..=0x04FF`: tín hiệu điều phối mở đồng thời TCP
- `0x8000..=0xFFFF`: mở rộng kiểm soát tùy biến nghiệp vụ tầng trên

```mermaid
sequenceDiagram
  participant A as Nút A (mpath-hio / mô phỏng)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nút B

  A->>Ctl: Thiết lập kênh kiểm soát (SSH stdio / trung chuyển / kết nối trực tiếp)
  Ctl-->>B: Thiết lập kênh kiểm soát tin cậy hai chiều
  Note over A,B: Đường dự phòng sẵn sàng, có thể tạo phiên qua RelayLink không chờ

  par Giai đoạn 1: Trao đổi hồ sơ và phán quyết vai trò (0x0100)
    A->>B: PunchProfile (NatType, địa chỉ ứng cử, local_nonce)
    B->>A: PunchProfile (NatType, địa chỉ ứng cử, remote_nonce)
  end
  Note over A,B: Khi cả hai cùng khởi động đục tường, phá thế bế tắc chống va chạm không trạng thái theo local_nonce > remote_nonce

  alt Điều kiện kết nối trực tiếp thỏa mãn
    Note over A,B: Chọn chiến lược theo ma trận NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: Tín hiệu định thời phối hợp PunchStrategy::initiate
    B-->>A: PunchStrategy::respond phản hồi và gắn socket cục bộ
    A<-->B: Khám phá đồng thời cùng handle và xác thực PunchPacket
    Note over A,B: Chuyển giao Vec<PunchedPath> sang mpath-core tập hợp đa đường không đổi fd
  else Bức tường đối xứng chặn hoặc đường hết thời gian chờ rút lui
    Note over A,B: Chuyển sang rút lui và bảo vệ danh sách đen, giữ lại đường dự phòng RelayLink
  end
```

## Thiết kế bất đồng bộ và zero-copy

- Truyền quyền sở hữu hoàn tất: `AsyncLink<B: OwnedBuf>` hoàn trả quyền sở hữu đệm theo đường cũ qua `send_to(dst, buf)` và `recv_from(buf)`, kết hợp `SlabPage` và `LocalSlabPool` đạt zero phân bổ heap ở trạng thái ổn định, tự động kích hoạt `UDP_SEGMENT` gửi hàng loạt trên Linux, chạy liền mạch trên Windows và macOS.
- Tách rời mặt kiểm soát và mặt dữ liệu: `ControlBootstrap` và `ControlChannel` chỉ chịu trách nhiệm thiết lập tín hiệu khởi tạo và phân phát tin nhắn không gắn kết, thích ứng SSH stdio, trung chuyển, truyền tùy biến hoặc khởi động kết nối trực tiếp.
- Đục tường đối xứng có thể gắn tháo: `PunchStrategy<B, H>` đóng gói thống nhất đầu chủ động `initiate` và đầu thụ động `respond`, chiến lược Cone, Sym (bao gồm mảng 84/25 socket EasyTier và phun cổng LCG chu kỳ đầy đủ) và TCP mở đồng thời đều hợp nhất vào `mpath-punch`; `DualStackProfile` đồng thời chạy đua song song trên bốn kênh độc lập: IPv4 công cộng, IPv6 công cộng, IPv4 mạng phủ/mạng nội bộ (Tailscale / LAN) và IPv6 mạng phủ, kênh nào trúng trước thì thiết lập phiên, các kênh còn lại được `HioMpPathAdder` tập hợp nóng trực tuyến; MTU đường đi dùng IPv4 `1340->1472 B` và IPv6/mạng phủ `1200->1452 B` phân loại khám phá, kết hợp bảo vệ `dont_frag_ok`, thu hẹp cận trên `EMSGSIZE` zero RTT và phát hiện hố đen luồng hỗn hợp để hạ cấp tái khám phá theo nhu cầu.
- Đa đường bất đồng bộ không chặn và điều phối nghẽn tắc theo luồng: Mỗi đường chặn được một nhiệm vụ TX độc lập xử lý bất đồng bộ, loại bỏ head-of-line blocking trên đường chậm; `StreamClass` gán `Highspeed` (tách rời gradient trễ và mất gói ngẫu nhiên, trTCM giới hạn băng thông tự thích ứng mở khóa tái khám phá) cho luồng thông lượng cao và on-demand, gán `Smooth` cho luồng đồng bộ nền, kết hợp ECF/BLEST điều phối RTT dị thể tránh chạy hỗn hợp mạng công cộng và tunnel trễ thấp gây reordering blocking; con đường TCP khai báo `RELIABLE_STREAM` bỏ qua truyền lại cấp gói và kiểm soát nghẽn tắc thứ cấp.

## Lựa chọn mô phỏng mạng và framework tích hợp

So sánh các phương án mô phỏng mạng phổ biến trong Rust như sau:

| Phương án                | Cơ chế hoạt động                                                       | Tầng áp dụng                                  | Độ phù hợp với `hio` và máy trạng thái truyền dẫn                                                                                 |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Đồng hồ ảo tất định và hàng đợi có thể ghép                            | UDP / QUIC protocol stack                     | Gần nhất về tư duy nhưng không tự nhiên thích ứng `AsyncLink<OwnedBuf>` và ma trận NAT đa đường                                   |
| `turmoil`                | Can thiệp `tokio::net` tiêm trễ và mất gói                             | Dịch vụ phân tán Tokio                        | Gắn với `tokio`, không áp dụng cho sans-I/O và `hio`                                                                              |
| `madsim`                 | Thay thế runtime Tokio và chiếm đoạt đồng hồ cùng nguồn ngẫu nhiên     | Kiểm thử tất định cluster Tokio               | Gắn chặt `tokio`, kéo theo phụ thuộc runtime nặng                                                                                 |
| `Linkem`                 | `netns` Linux và NIC ảo `netem` kernel                                 | Ép tải black-box binary thực trên Linux       | Phụ thuộc quyền root Linux, không thể tái hiện cấp mili-giây cục bộ trên macOS                                                    |
| [mpath-sim](./mpath-sim) | Đồng hồ sự kiện rời rạc tất định, `LinkProfile` và NAT ảo 9 trạng thái | Nhân giao thức, máy đục tường và driver `hio` | Zero phụ thuộc runtime bên ngoài, hỗ trợ tái hiện cấp mili-giây trong 10s mất gói WAN, giới hạn token bucket ISP và đục tường NAT |

Gói mô phỏng đặt `publish = false` trong `Cargo.toml`, vấn đề ưu tiên tái hiện và sửa chữa offline trong [mpath-sim](./mpath-sim) trước, sau đó mới chạy thử nghiệm thực tế đa máy trên mạng công cộng.

## Danh sách module

Workspace bao gồm 17 gói có tính kết hợp cao, kích hoạt toàn bộ zero `Arc` / `Mutex` / biến atomic và cổng tĩnh toàn `ihash`:

### Giao diện cơ bản và tầng giao thức

- [mpath-codec](./mpath-codec): Trình mã hóa/giải mã nhị phân, định nghĩa `Reader`, `Writer`, `Encode` và `Decode`.
- [mpath-link](./mpath-link): Mô hình địa chỉ liên kết và bit năng lực không phụ thuộc runtime, định nghĩa `AsyncLink<B: OwnedBuf>` bất đồng bộ zero-copy.
- [mpath-ctl](./mpath-ctl): Trừu tượng thiết lập mặt kiểm soát và kênh tín hiệu tách rời, định nghĩa `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` và `ControlMsg` phân vùng.
- [mpath-doh](./mpath-doh): Trình phân giải DoH RFC 8484 đa nguồn dựa trên `hio`, tích hợp danh sách trắng IP khởi động trong và ngoài nước, đua hedging và lọc đầu độc.
- [mpath-nat](./mpath-nat): Mô hình `NatType` 9 trạng thái, mã hóa/giải mã STUN RFC 5389, `NatClassifier` và mã hóa/giải mã không trạng thái NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): Khám phá IPv4 / IPv6 công cộng dual-stack, trích xuất địa chỉ mạng phủ (Tailscale/WireGuard) phân tuyến, khởi động lạnh DHT Mainline IPv6 BT (BEP 32 / BEP 42) cùng mirror đại học, giám sát sự kiện ngắt kết nối đa nền tảng và cache SPSC đa nhân.
- [mpath-obfs](./mpath-obfs): Hỗ trợ đầu nháo `ihash` tốc độ cao (20 byte) và AEAD phần cứng đơn pass `AES-128/256-GCM` / `AEGIS-128L` (32 byte), kết hợp giải multiplexing phiên `O(1)` và cửa sổ trượt `2048` bit chống phát lại.

### Kiểm soát nghẽn tắc, nhân, đục tường và tầng runtime

- [mpath-cc](./mpath-cc): Engine kiểm soát nghẽn tắc liệt kê tĩnh đa chiến lược (`Congestion` nâng cao `CoreState` chia sẻ, bao gồm chiến lược `Highspeed`, `Smooth`, `Balanced`, `Fixed` và chuyển nóng).
- [mpath-core](./mpath-core): Máy trạng thái ARQ đa đường thuần sans-I/O, cung cấp không gian số gói độc lập, `FlightRing` theo dõi trong hành vòng dài cố định, sliding bitmap `RecvBitmap`, `SNACK` 64-bit xuyên đường, hạ tần `ACK_FREQUENCY`, `SkipSeq` loại bỏ, `RELIABLE_STREAM` bypass, sao chép gói đuôi vi trùng và đường nhận zero-copy `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): Điều phối đục tường song song dual-stack và thực hiện đa chiến lược, tích hợp `DualStackProfile`, `PunchCoordinator` cùng chiến lược Cone UDP (`0x0200`), quét tần dự đoán NAT đối xứng (`0x0300`), TCP mở đồng thời (`0x0400`).
- [mpath-hio](./mpath-hio): Runtime bất đồng bộ zero-copy đơn nhân và phương tiện truyền dẫn dựa trên `hio`, cung cấp `SlabPage`, `LocalSlabPool`, truyền nhận hàng loạt và offload `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` bitmap 4 cấp, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` thêm đường động nóng và thu hồi slot đường chết cùng `MpShardHandle`.
- [mpath-boot](./mpath-boot): Tầng khởi động đục tường 4 kênh dual-stack, đua UDP, TCP mở đồng thời, tập hợp nóng và roaming có thể tái sử dụng, cho phép `msync` và `bbb` cùng các công cụ tầng trên kết nối trực tiếp.
- [mpath-ssh](./mpath-ssh): Kênh kiểm soát SSHv2 bất đồng bộ native trên `hio`, truyền `ControlMsg` qua stream chuẩn mà không cần khởi tạo tiến trình `ssh` bên ngoài.

### Trình cuối ứng dụng, engine đồng bộ và gói mô phỏng

- [bbb-term](./bbb-term): Máy trạng thái trình cuối không phụ thuộc runtime (trình phân tích VT, tính toán khác biệt lưới Screen, render tăng phân ANSI và engine dự đoán lặp cục bộ).
- [bbb](./bbb): Trình cuối tương tác đa đường yếu mạng đa nền tảng và công cụ thực thi lệnh dòng đơn, kết hợp đục tường toàn kênh `mpath-boot`, dự đoán lặp `bbb-term` và tự động kết nối lại liền mạch.
- [msync](./msync): Engine đồng bộ tăng phân tốc độ cao đa đường dựa trên chia khối FastCDC, so khớp tổng hợp phạm vi, đẩy tăng phân zero RTT, `Rc<[ChunkMeta]>` và `ComputePool` SPSC mỗi nhân, pass-through `zstd` tự thích ứng, khởi động kiểm soát SSH, pool đa cổng cố định ngẫu nhiên hệ điều hành và chạy song song UDP/TCP tách rời.
- [mpath-sim](./mpath-sim): Gói mô phỏng mạng sự kiện rời rạc tất định, giới hạn token bucket ISP, trung chuyển tái sử dụng `ChannelData` `RelayLink`, NAT ảo 9 trạng thái cùng gói thử nghiệm tiêm sự cố end-to-end và đục tường NAT (`publish = false`).
