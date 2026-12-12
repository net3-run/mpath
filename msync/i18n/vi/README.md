# Đồng bộ tệp tăng dần đa đường dẫn

`msync` là công cụ dòng lệnh đồng bộ tăng dần dành cho môi trường độ trễ cao, mất gói ngẫu nhiên và phân phối thư mục xuyên mạng, cũng có thể dùng làm thư viện nhúng.

Nó thiết lập kênh điều khiển qua [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) và tự động khởi động trình nhận ở phía xa, truyền đồng thời qua bốn kênh đục lỗ trên mạng công cộng hai giao thức và mạng phủ; khi đục lỗ thất bại, chuyển sang tổng hợp đa luồng TCP của [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) và dùng DPLPMTUD để thăm dò thích ứng MTU đường dẫn.

Mặt phẳng dữ liệu sử dụng phân đoạn nội dung FastCDC, so khớp tóm tắt phạm vi, đẩy trực tiếp tăng dần zero RTT và luồng khung `Bytes` không sao chép, truyền xuyên `zstd` thích ứng theo tốc độ đường truyền thực tế. Chỉ mục thư mục là bảng sắp xếp phẳng kèm tóm tắt tiền tố; phân đoạn tệp lớn, băm gốc BLAKE3 và tóm tắt từng phân đoạn đều hoàn thành trong cùng một lượt đọc đĩa.

## So sánh hiệu năng

${ ./bench/overview.md }

## Cài đặt

Cả máy khách lẫn trình nhận phía xa đều phải cài đặt `msync`. Khi phía xa chưa cài đặt, dòng lệnh trả về mã thoát `127` kèm hướng dẫn cài đặt:

```bash
cargo install msync
```

Khi chỉ tích hợp làm thư viện đồng bộ tăng dần bất đồng bộ, có thể tắt tính năng `cli` mặc định trong `Cargo.toml` (`default-features = false`).

## Sử dụng

Cú pháp tham số vị trí nhất quán với các công cụ đồng bộ thư mục thông dụng. Sau khi thiết lập kênh điều khiển lần đầu qua SSH, quá trình đục lỗ và truyền đồng thời sẽ tự động hoàn tất:

```bash
# Đẩy thư mục cục bộ đến phía xa
msync -avz ./src user@host:/srv/assets

# Xem trước kế hoạch tăng dần và loại trừ tệp nhật ký, tệp tạm
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Kéo từ phía xa về thư mục cục bộ
msync -avz user@host:/srv/assets ./dst
```

Chế độ kết nối trực tiếp lắng nghe nhiều cổng UDP ở phía xa; máy khách chỉ cần một địa chỉ đầu vào, giai đoạn bắt tay sẽ tự động mở rộng ra toàn bộ các cổng:

```bash
# Phía xa lắng nghe; :0 do hệ thống gán cổng và giữ cố định giữa các phiên
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Đẩy, kéo hoặc đồng bộ hai chiều
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Thăm dò loại NAT cục bộ và địa chỉ dự phòng cho mạng hai giao thức/mạng phủ
msync probe
msync probe --json
```

### Thư viện nhúng

```rust
//! Minh họa cách dùng `StandaloneSecretAuth`, `bind_listener`, `serve_conn` và `run_pull` trong thời chạy `hio` đơn luồng để thực hiện đồng bộ kéo vòng lặp cục bộ.

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## Bảo mật

Chế độ UDP/TCP kết nối trực tiếp bắt buộc phải cung cấp khóa chia sẻ (`--secret` hoặc `--secret-file`); nếu thiếu sẽ báo lỗi và thoát ngay, không còn chuyển về giá trị mặc định tích hợp. Chỉ dùng cho thử nghiệm cục bộ mới có thể dùng `--insecure-dev-secret`. Nếu lời gọi thư viện không thiết lập `SyncConfig::session_key`, hệ thống sẽ cảnh báo và dùng khóa phát triển công khai; môi trường sản xuất bắt buộc phải truyền rõ.

Mặt phẳng dữ liệu mã hóa AES-256-GCM định hướng, được dẫn xuất từ khóa phiên, kèm xác minh từng gói và cơ chế chống phát lại; khung điều khiển bị sửa đổi hoặc giả mạo sẽ bị từ chối ngay ở giai đoạn giải mã. Khóa được che bớt trong đầu ra `Debug` và xóa bằng zero khi giải phóng.

Phân giải đường dẫn ghi xuống đĩa lấy mô tả tệp của thư mục gốc đồng bộ làm neo: trên Linux ưu tiên `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, các hệ thống Unix khác kiểm tra từng cấp bằng `O_NOFOLLOW`, ngăn chặn thoát ra ngoài qua liên kết tượng trưng. Giữa bước kiểm tra và việc mở theo đường dẫn sau đó vẫn có cửa sổ thay thế đồng thời; để loại bỏ triệt để TOCTOU cần chuyển toàn bộ đọc-ghi xuống đĩa sang thao tác tương đối fd, đây là hạng mục cải tiến tiếp theo.

## Bộ đệm trạng thái

Thư mục `.msync/` trong thư mục gốc đồng bộ lưu chỉ mục phân đoạn và mốc cơ sở đồng bộ, dùng để bỏ qua tệp không thay đổi. Tệp trạng thái có đuôi kiểm tra 16 byte; sau khi ghi xong sẽ đồng bộ xuống đĩa và làm mới thư mục cha; bộ đệm bị mất điện hoặc bị cắt cụt sẽ bị loại bỏ khi tải và được xây lại như lần đồng bộ đầu.

Mỗi thư mục chỉ cho phép một phiên ghi tại một thời điểm: `.msync/state.lock` được chiếm bằng `File::try_lock`, người ghi thứ hai sẽ báo lỗi ngay. Chế độ diễn tập không tạo thư mục này.

## Tham số

### Tham số chung

- `-a`, `--archive`: cài đặt sẵn đồng bộ lưu trữ, cờ tương thích, kích hoạt duyệt đệ quy thư mục.
- `-r`, `--recursive`: quét đệ quy thư mục (mặc định bật).
- `-z`: bật cài đặt sẵn nén truyền `zstd`.
- `-v`, `--verbose`: hiển thị chi tiết thống kê truyền.
- `-q`, `--quiet`: ẩn đầu ra không phải lỗi.
- `-P`, `--progress`: hiển thị thông tin đo tiến độ truyền.
- `-n`, `--dry-run`: diễn tập kế hoạch đồng bộ, không ghi hoặc xóa tệp trên đĩa.
- `--stall-timeout <SECS>`: ngừng nếu không có byte tăng dần nào được nhận hoặc ghi xuống đĩa vượt quá số giây quy định (mặc định `60`, `0` để vô hiệu).
- `--exclude <PATTERN>`: loại trừ đường dẫn theo mẫu ký tự đại diện, có thể chỉ định nhiều lần.
- `--subdir <PATH>`: giới hạn phạm vi đồng bộ trong thư mục con tương đối.
- `--no-gitignore`: không đọc `.gitignore`.
- `--ignore-file <PATH>`: chỉ định tệp quy tắc bỏ qua tùy chỉnh.
- `--delete`: đồng bộ thao tác xóa sang phía đối diện.
- `--conflict <POLICY>`: chính sách xử lý xung đột, có thể chọn `newest` (mặc định) hoặc `keep-both`.
- `--watch`: liên tục theo dõi thay đổi hệ thống tệp và đồng bộ tăng dần.

### Truyền và kết nối

- `-p`, `--ssh-port <PORT>`: ghi đè cổng kết nối SSH.
- `-i`, `--identity <KEY_PATH>`: chỉ định khóa riêng SSH, có thể chỉ định nhiều lần.
- `--remote-bin <BIN>`: đường dẫn `msync` được chạy ở phía xa, mặc định `msync`.
- `--strict-host-key <POLICY>`: chính sách khóa máy chủ SSH, có thể chọn `accept-new` (mặc định), `strict`, `insecure`.
- `--tcp-only`: bỏ qua đục lỗ UDP, kích hoạt tổng hợp đa luồng TCP của [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) qua điều phối SSH.
- `--ports <N>`: số cổng UDP đồng thời để tổng hợp, khoảng `1..=8`, mặc định `4`.
- `--tcp-conns <N>`: số kết nối TCP đồng thời khi chuyển TCP hoặc dùng `--tcp-only`, khoảng `1..=6`, mặc định `3`, dùng chung một cổng lắng nghe ngẫu nhiên.
- `--workers <N>`: số luồng tính toán, `0` để tự động phân bổ.
- `--no-pin`: tắt tính năng gắn luồng vào lõi CPU.
- `--cc <MODE>`: Chế độ kiểm soát tắc nghẽn, có thể chọn `highspeed` (mặc định), `smooth`, `balanced`.
- `--compress <LEVEL>`: Mức `zstd`, có thể chọn `auto` (mặc định), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Xác thực và đầu ra

- `--secret <TEXT>`: Khóa chia sẻ cho chế độ kết nối trực tiếp.
- `--secret-ro`: Xác thực với quyền chỉ đọc.
- `--secret-file <PATH>`: Đọc khóa chia sẻ từ tệp.
- `--insecure-dev-secret`: Cho phép dùng khóa phát triển tích hợp, chỉ dành cho kiểm thử cục bộ.
- `--json`: Xuất dữ liệu đo lường truyền tải ở dạng JSON.
- `-V`, `--version`: Hiển thị thông tin phiên bản.

### Lệnh con

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Giám sát thư mục; `--once` tương đương `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Đẩy thư mục hoặc tệp đơn lẻ.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Kéo về thư mục cục bộ.
- `sync <LOCAL_DIR> <PEER>`: Đồng bộ hai chiều.
- `probe`: Xuất hồ sơ NAT và giao diện của máy cục bộ, có thể dùng kèm `--json`.

## Chi tiết đánh giá hiệu năng

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Vi kiểm chuẩn Criterion đơn máy (macOS arm64): tải hỗn hợp 64 MiB một lượt FastCDC + BLAKE3 đạt khoảng 966 MiB/s; chèn 100.000 mục chỉ mục phẳng mất khoảng 21,1 ms (4,7 M mục/s).

${ ./bench/detail.md }
