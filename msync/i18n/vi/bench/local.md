### Vòng lặp cục bộ

Đường vòng lặp không có độ trễ mạng hay mất gói, dùng để quan sát giao thức, băm và chi phí đĩa. Máy thử nghiệm là Apple M2 Max (12 nhân, 64 GiB), macOS 27.0.1; `msync` chạy vòng lặp UDP bốn cổng bằng `serve` và `sync`, `rsync 3.5.2` thực hiện sao chép thư mục cục bộ. Mỗi nhóm chạy luân phiên 5 lần và lấy giá trị trung vị, kiểm tra toàn bộ SHA-256 trước và sau truyền, tắt nhật ký gỡ lỗi.

`rsync` ở chế độ tăng dần dùng `--no-whole-file --modify-window=-1`, tránh việc thời gian sửa đổi cấp giây mặc định bỏ sót các thay đổi dưới giây; `rsync` dùng `--delete`, `msync` dùng `--no-gitignore` để khớp toàn bộ thư mục với `rsync`.

Đồng bộ toàn bộ:

| Kịch bản           | Số tệp |   Dung lượng |   msync | rsync -a | Tỷ lệ thời gian |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Tải hỗn hợp một tệp |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Tệp nhỏ         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Kho mã nguồn       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Nguồn crate       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Bộ nhớ đỉnh:

| Kịch bản           |   msync |   rsync |
| :------------- | ------: | ------: |
| Tải hỗn hợp một tệp | 568 MiB | 9.2 MiB |
| Tệp nhỏ         |  26 MiB | 9.3 MiB |
| Kho mã nguồn       |  74 MiB |  10 MiB |
| Nguồn crate       |  85 MiB |  23 MiB |

Đồng bộ tăng dần, sửa đổi 4 KiB trong tệp lớn nhất, kịch bản một tệp sửa đổi thêm 1 MiB:

| Kịch bản           |        Lượng thay đổi |   msync | rsync -a | Tỷ lệ thời gian |
| :------------- | ------------: | ------: | -------: | -----: |
| Tải hỗn hợp một tệp | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Kho mã nguồn       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Nguồn crate       |         4 KiB |   72 ms |   199 ms |  2.76x |

Trong kịch bản toàn bộ một tệp, `msync` truyền khoảng 539 MiB ở trạng thái ổn định, `rsync` truyền nguyên bản 1153 MiB; văn bản nén được sẽ thu nhỏ đáng kể sau zstd, các đoạn ngẫu nhiên không nén được về cơ bản giữ nguyên kích thước. Ở kịch bản tăng dần, `msync` chỉ truyền 24 đến 62 KiB tóm tắt khối và khối thay đổi, các khối còn lại được tái sử dụng từ tệp cũ cục bộ.

Băng thông vòng lặp dư dả và độ trễ gần bằng không, việc tái tạo tăng dần cục bộ của `rsync` đã đủ nhanh, do đó `msync` ở chế độ tăng dần một tệp chậm hơn `rsync`. Nút thắt cổ chai tăng dần trên đường truyền công cộng là độ trễ khứ hồi chứ không phải đĩa cục bộ; lúc này, truyền theo khối và tái sử dụng cục bộ của `msync` chiếm ưu thế hơn, xem dữ liệu thực tế trên đường công ở mục trước.

Bộ nhớ đỉnh của `msync` cao hơn `rsync`, chủ yếu đến từ vùng đệm trang nhận của `hio` và cửa sổ đang truyền của `mpath`. Hiện giữ theo mức đỉnh, sau này có thể thu chặt theo MTU đường truyền và số byte đang truyền.

Tái hiện:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
