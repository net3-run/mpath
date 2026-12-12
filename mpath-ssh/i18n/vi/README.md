# Truyền tải mặt điều khiển từ xa

`mpath-ssh` triển khai trực tiếp ngăn xếp giao thức SSHv2 trên nền tảng bất đồng bộ `hio`, không phụ thuộc tiến trình con `ssh` bên ngoài hay `tokio`. Nó có thể khởi chạy máy chủ ở phía xa và truyền tín hiệu điều khiển [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) qua đầu vào/đầu ra tiêu chuẩn.

Hỗ trợ trao đổi khóa `curve25519-sha256`, mã hóa xác thực `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` và `aes128-gcm@openssh.com`, xác minh cấu hình OpenSSH và máy chủ `known_hosts`, cũng như xác thực bằng `ssh-agent`, tệp khóa và mật khẩu.

## Sử dụng và giao diện

```rust
//! Minh họa cách phân tích mục tiêu từ xa, đọc các quy tắc cấu hình OpenSSH, chuyển nghĩa lệnh từ xa và khởi tạo `SshTarget`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshTarget, parse_remote_spec, parse_ssh_config,
  shell_quote,
};

fn main() -> aok::Result<()> {
  let spec = parse_remote_spec("deploy@edge.example.com:/data/assets");
  let RemoteSpec::Remote {
    user,
    host,
    port,
    path,
  } = spec
  else {
    return Err(aok::anyhow!("expected remote SSH spec"));
  };

  let config_txt = "\
Host edge.example.com
  HostName 203.0.113.10
  User ops
  Port 2222
  StrictHostKeyChecking accept-new
";
  let rule_li = parse_ssh_config(config_txt);
  let target = SshTarget::resolve_with_rules(
    &host,
    user.as_deref(),
    port,
    None,
    Some(HostKeyPolicy::AcceptNew),
    &rule_li,
  );
  assert_eq!(target.user, "deploy");
  assert_eq!(target.hostname, "203.0.113.10");
  assert_eq!(target.port, 2222);

  let _auth = SshAuthConfig::default();
  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  println!("target={} remote_cmd={}", target.hostname, remote_cmd);
  aok::OK
}
```

### Phân tích mục tiêu từ xa

`parse_remote_spec` phân tích các dạng `user@host:path`, `[ipv6]:path` và `ssh://`. `SshTarget` kết hợp tệp `~/.ssh/config` (bao gồm `ProxyJump` và `RequestTTY`) với các tham số ghi đè từ dòng lệnh để tạo ra mục tiêu kết nối cuối cùng.

### Máy khách SSH và kênh thực thi

`SshClient` hoàn tất bắt tay truyền tải dựa trên luồng TCP bất đồng bộ `hio`, hỗ trợ xác thực bằng tệp khóa, `ssh-agent` hoặc mật khẩu (đầu ra `Debug` của `SshAuthConfig` che toàn bộ thông tin nhạy cảm; khi phiên bị hủy, vật liệu khóa AEAD, `Poly1305` và `PadRng` được xóa sạch).

`SshExecChannel` mở kênh thực thi từ xa trên một kết nối duy nhất, đọc/ghi hai chiều luồng tiêu chuẩn theo cửa sổ byte; hỗ trợ `ProxyJump` nhiều bước lặp (giới hạn độ sâu 8) và luân phiên khóa KEX chủ động từ phía máy khách khi đạt số byte truyền hoặc thời gian quy định. Trong chế độ strict-KEX, số thứ tự được đặt lại và đánh thức các tác vụ đang chờ. Kích hoạt tính năng `test-util` cho phép xuất bản thay thế kiểm thử `MockSshServer` có thể tái sử dụng.

### Kênh điều khiển

- `SshControlChannel`: thiết lập `ControlChannel` trên `SshExecChannel` đã được xác thực, đọc khung dẫn đầu `MPCTL1\n` và gửi/nhận các thông điệp điều khiển [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) có tiền tố độ dài; khi phía xa thiếu tệp có thể thực thi (mã thoát 127), trả về lỗi kèm gợi ý cài đặt.
- `StdioControlChannel`: triển khai ở phía máy chủ, dựa trên đường ống đầu vào/đầu ra tiêu chuẩn để gửi/nhận các thông điệp điều khiển [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) có tiền tố độ dài 4 byte định dạng big-endian.

### Chính sách khóa máy chủ

`HostKeyPolicy` kiểm soát hành vi xác minh chữ ký của `~/.ssh/known_hosts`: `Strict` khớp chính xác, `AcceptNew` tin tưởng lần đầu và ghi vào, `Insecure` bỏ qua xác minh.
