# Đầu cuối mạng yếu đa đường truyền đa nền tảng

`bbb` là công cụ đầu cuối tương tác mạng yếu đa nền tảng và thực thi lệnh một dòng. Nó sử dụng [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) để khởi tạo mặt phẳng điều khiển SSH và tự động khởi động phiên từ xa, thông qua [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) đồng thời thử UDP hole-punching trên bốn kênh IPv4 / IPv6 mạng công, mạng phủ và LAN cùng TCP aggregation chia sẻ, do [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) cung cấp đồng bộ trạng thái, truyền xuyên kiểu con trỏ và dự đoán phím cục bộ.

Tất cả các phiên chia sẻ cùng một pool cổng daemon trong nền. Sau khi chuyển đổi giữa Wi-Fi và mạng di động hoặc mất mạng tạm thời, hệ thống tự động khoan lỗ mới và khôi phục phiên gốc, không cần thoát đầu cuối từ xa hoặc nạp lại `tmux`.

## So sánh hiệu năng

${ ./bench/overview.md }

## Cài đặt

Chạy `bbb` đồng thời ở hai đầu. Sau khi build trong repo này, có thể phân phối theo cấu hình `~/.config/action`, hoặc compile cục bộ trực tiếp:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Sử dụng

Cú pháp đăng nhập tương tác và lệnh một dòng giống `ssh`; khi gặp TTY và lệnh từ xa, sẽ tự động phân bổ hoặc bỏ qua PTY theo quy ước SSH.

```bash
# Đăng nhập đầu cuối từ xa tương tác
bbb user@host

# Thực thi lệnh một dòng từ xa (không phân bổ PTY)
bbb user@host ls -la

# Buộc phân bổ PTY để vào chương trình tương tác từ xa
bbb -t user@host tmux attach

# Kết nối trực tiếp cổng daemon đã biết và UUID phiên mà không qua SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Khởi động lại daemon từ xa (thực thi sau khi nâng cấp bbb từ xa)
bbb --restart user@host

# Chỉ khởi động lại daemon máy local
bbb --restart

# Xem tiến trình bbb, kết nối và trạng thái khoan lỗ trên máy local
bbb --status

# Đồng thời xem trạng thái máy chủ từ xa (kéo một snapshot qua SSH)
bbb --status user@host

# Đầu ra có thể đọc bằng máy
bbb --status --json
```

Khi giao thức khởi tạo giữa client và `bbb` từ xa không khớp, hệ thống sẽ báo lỗi phiên bản không tương thích ngay ở giai đoạn khởi tạo, không tự động hạ cấp im lặng. Sau khi nâng cấp binary ở hai đầu, dùng `bbb --restart user@host` để daemon từ xa chuyển sang binary mới; khởi động lại sẽ chấm dứt các phiên đang chạy trên daemon đó.

### Tham số dòng lệnh

- `-t`, `--tty`: Buộc phân bổ PTY dù đã chỉ định lệnh từ xa.
- `-T`, `--no-tty`: Tắt phân bổ PTY, không thể dùng chung với `-t`.
- `-p`, `--port <PORT>`: Ghi đè cổng SSH từ xa.
- `-i`, `--identity <PATH>`: Chỉ định đường dẫn khóa bí mật SSH.
- `--ssh-host-key <POLICY>`: Chính sách khóa máy chủ SSH, có thể chọn `strict`, `accept-new` (mặc định), `no`.
- `--remote-bin <BIN>`: Tên file thực thi của `bbb` được khởi động từ xa qua SSH, mặc định `bbb`.
- `--predict <MODE>`: Dự đoán echo cục bộ, có thể chọn `always` (mặc định), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Số cổng UDP gắn đồng song song cho mỗi họ địa chỉ, khoảng `1..=8`, mặc định `4`.
- `--tcp-only`: Tắt UDP hole-punching, sử dụng trực tiếp kênh TCP chia sẻ.
- `--timeout <SEC>`: Số giây để thu hồi PTY của phiên từ xa sau khi không có heartbeat và không có gói dữ liệu liên lạc, mặc định `86400`, `0` không thu hồi.
- `--daemon-idle <SEC>`: Số giây để daemon thoát và xóa socket sau khi số phiên về 0, mặc định `60`, `0` chạy thường trực.
- `--sock <PATH>`: Ghi đè đường dẫn socket Unix của daemon cấp người dùng cục bộ.
- `--restart`: Khởi động lại daemon cấp người dùng; khi có `[user@]host` thì khởi động lại máy đó qua SSH, không có thì khởi động lại máy local.
- `--direct <ADDR>`: Không qua SSH, kết nối trực tiếp endpoint UDP/TCP của daemon đang chạy.
- `--uuid <HEX>`: Khóa phiên 32 bit hex dùng cùng `--direct`.
- `--status`: Xuất trạng thái daemon và phiên trên máy local; khi có `[user@]host` thì đồng thời xuất trạng thái từ xa.
- `--json`: Xuất kết quả `--status` hoặc `--ls` dạng JSON.
- `--daemon`: Khởi động tường minh chế độ daemon cổng chia sẻ trong nền.
- `--serve-session`: Thực thi khởi tạo khung `MPCTL1` qua stdin/stdout, giao phiên đơn cho daemon cấp người dùng quản lý.
- `--ls`: Liệt kê các phiên đang sống trong daemon cấp người dùng trên máy local.
- `--attach <ID>`: Nối lại PTY của phiên đang sống trên máy local, đồng bộ toàn màn hình từ khung 0; trong TTY có thể dùng `Ctrl-^ d` để giữ phiên từ xa và tách ra, `Ctrl-^ .` để ngắt kết nối.
- `--kill <ID>`: Chấm dứt phiên đang sống với ID phiên 32 bit hex được chỉ định.

### Xem trạng thái

`bbb --status` đọc snapshot có phiên bản do mỗi tiến trình ghi vào thư mục chạy, mặc định `<socket 目录>/bbb-stat/<pid>.stat`, làm mới mỗi giây, dọn sau khi tiến trình thoát hoặc mất liên lạc 30 giây. Do đó:

- `--status` và daemon không có thêm message IPC mới, nên không có ràng buộc phiên bản giao thức;
- Trước khi daemon chết giả hoặc mạng phục hồi vẫn có thể đọc trạng thái;
- Dung lượng snapshot có giới hạn cố định, bảng đường dẫn tối đa 32 mục, không phình to tuyến tính theo số đường dẫn.

Đầu ra chia thành ba đoạn: `daemon` liệt kê cổng nghe, số phiên và chính sách thoát khi nhàn rỗi; `client` liệt kê đối tác, thời lượng phiên, giai đoạn, rtt/mất gói, tổng phát/nhận và số đường dẫn; `paths` liệt kê theo slot loại lane, trạng thái, rtt, mất gói, cửa sổ, đang bay, tổng phát/nhận và địa chỉ đầu này/đối đầu. Trên terminal thì tô màu theo trạng thái, ngoài terminal hoặc `--json` thì xuất văn bản thuần hoặc JSON.

### Khôi phục mạng yếu

Khôi phục bật mặc định, không cần cấu hình. Client im lặng 600 ms được xác định là mất liên lạc, khôi phục theo thứ tự sau:

1. Dùng địa chỉ ứng viên đã biết gần nhất để khoan lỗ mới (UDP, ngân sách 2,5 giây);
2. Đồng thời kết nối trực tiếp cổng TCP chia sẻ phía đối tác, bên nào thành công trước thì thắng;
3. Khi cả hai đều thất bại, khởi tạo lại qua SSH: khởi động `--serve-session` từ xa, trao đổi hồ sơ khoan lỗ mới nhất của hai bên, phía server khoan lỗ lại tới địa chỉ mới của client, và thêm nóng liên kết mới vào cùng một phiên mpath (uuid không đổi, PTY từ xa và trạng thái stream được giữ nguyên).

Căn cứ để xác định mất liên lạc là message mà client nhận được. Để tránh phiên nhàn rỗi bị đánh giá nhầm, daemon khi nhàn rỗi mỗi giây bắt buộc gửi một lần đồng bộ trạng thái (PTY) hoặc heartbeat 2 byte (exec), và lập tức phản hồi mỗi heartbeat của client; chỉ khi thực sự không có tín hiệu hai chiều mới kích hoạt khôi phục. Bước 3 phụ thuộc vào SSH (kênh TCP đi ra thông thường) để đàm phán lại địa chỉ ứng viên, phía server xử lý `CreateSession` cùng uuid theo kiểu lũy đẳng, chỉ khoan lỗ lại, không tạo lại phiên. Ngân sách tổng cho một lần khôi phục là 60 giây, sau thất bại thì backoff thử lại theo 2/3/5/8/10 giây.

Khi phiên phía server đã không còn (ví dụ `--timeout` từ xa hết hạn hoặc daemon khởi động lại), khởi tạo lại sẽ tạo phiên mới, `conv_id` của liên kết cũ không còn khớp, khôi phục thất bại; lúc này dùng `bbb --restart user@host` để dọn dẹp rồi kết nối lại.

Công tắc chẩn đoán (không đặt trong sử dụng bình thường): `BBB_ROAM_TEST_SEC=<giây>` buộc thực thi một lần khôi phục khi phiên đến giây chỉ định; `BBB_ROAM_TEST_SSH_ONLY=1` bỏ qua hai bước đầu, chỉ đi SSH để khởi tạo lại.

### Daemon và bảo mật

- Sau khi chuẩn hóa thư mục socket, kiểm tra người sở hữu và quyền `0700`, bản thân socket là `0600`.
- Trước gói đầu, chặn client khác UID theo `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Daemon chỉ tiếp quản socket cũ khi đường dẫn khớp chính xác với `--sock` trên dòng lệnh, và phía đối tác đã thoát hoặc không phản hồi.
- Linux dùng `pidfd_open` + `pidfd_send_signal`, các Unix khác xác minh lại danh tính trong nền, loại bỏ TOCTOU do tái sử dụng PID.
- Đầu vào PTY, stdin của exec (Unix) và hàng đợi đầu ra của daemon đều đặt trần backpressure 4 MiB, tránh tắc nghẽn hoặc làm sập cả máy.

## Chi tiết đánh giá hiệu năng

${ ./bench/detail.md }
