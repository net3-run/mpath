### Liên kết có hướng trên mạng công cộng

Thực hiện kiểm tra đối chiếu theo cặp các liên kết có hướng giữa các máy chủ công cộng có thể kết nối trực tiếp: mỗi liên kết được triển khai độc lập một lần, sau đó lần lượt chạy tối đa 5 kịch bản để tránh sai lệch bộ nhớ đệm khi "cùng một máy vừa làm máy khách vừa làm máy chủ". Tổng cộng có 11 liên kết, 48 kịch bản hợp lệ; các tổ hợp còn lại không được đưa vào do tường lửa, NAT hoặc SSH hết thời gian chờ.

Công thức kiểm tra: tổng hợp UDP 4 cổng, kiểm soát tắc nghẽn `highspeed`, `--no-gitignore`; phía đối diện chạy `msync serve --once`, phía máy khách chạy `msync push`. `rsync` sử dụng `-a` và dùng cùng một cây ngữ liệu đã triển khai như `msync`. Thời gian chờ tối đa cho mỗi lần chạy là 30 s; nếu hết thời gian chờ sẽ được ghi là "thắng do hết thời gian chờ", không giả tạo giá trị.

#### Tổng quan các liên kết

| Liên kết    | Số kịch bản | Tổng msync | Tổng rsync | Tăng tốc tổng hợp | Trung bình nhân theo kịch bản |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea      |            3 |     41.64s |       Hết thời gian chờ | Thắng do hết thời gian chờ |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Tỷ lệ tăng tốc theo kịch bản

`s1_xz`: khoảng 16 MiB tệp `.tar.xz` không nén được; `s2_tar`: khoảng 18 MiB tệp `.tar` nén được; `s3_small`: khoảng 2000 tệp nhỏ; `s4_inc_tail` / `s5_inc_mid`: bổ sung thêm 64 KiB vào phần cuối / phần giữa của bản sao đã có.

| Liên kết    | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1       | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea      |  Hết thời gian chờ |   Hết thời gian chờ |     Hết thời gian chờ |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1      | 1.16x |      — |        — |           — |          — |

#### Dữ liệu cho thấy điều gì

1. Các liên kết có RTT cao và mất gói là mặt trận chính. Các liên kết xuyên lục địa như c1→sea, c2→n1, c3→n1 ổn định ở mức tăng tốc 2.5–4.7 lần; ở hướng n1→sea, cả ba kịch bản của rsync đều hết thời gian chờ 30 s, trong khi msync vẫn hoàn thành trong vòng 13–15 s. Điều này cho thấy một luồng TCP duy nhất đã không còn hiệu quả khi kết hợp giữa BDP cao và mất gói ngẫu nhiên, trong khi tổng hợp UDP đa cổng cùng cơ chế thăm dò băng thông kiểu BBR vẫn có thể tiếp tục truyền dữ liệu.
2. Lợi ích trên các liên kết RTT thấp bị thu hẹp. Các kịch bản tăng thêm phần cuối/phần giữa trên local→sea chỉ đạt 1.10–1.45 lần, còn tệp đơn không nén được trên sea→n1 chỉ đạt 1.16 lần. Khi RTT thấp, dây chuyền của rsync chưa bị RTT kìm hãm, trong khi bắt tay, thiết lập liên kết và xác nhận từng khối của msync lại trở thành chi phí cố định; đây không phải nút thắt cổ chai về thông lượng mà là vấn đề phân bổ chi phí cho các tác vụ nhỏ.
3. Kịch bản tệp nhỏ phụ thuộc vào chỉ mục thư mục chứ không phải tốc độ đường truyền. s3_small trên 9 liên kết có thể đo được đạt 1.45–3.53 lần, thấp hơn so với đa số tệp lớn trên cùng liên kết; việc chia khối, tạo tóm tắt và ghi từng tệp trong số 2000 tệp chiếm một phần đáng kể thời gian. Để tiếp tục tối ưu hóa, cần ưu tiên cải thiện dây chuyền chỉ mục/ghi đĩa thay vì tiếp tục thêm cổng.
4. Kịch bản tăng cường vẫn bị ràng buộc bởi yêu cầu "phải so sánh tóm tắt trước". Dù chỉ bổ sung thêm 64 KiB, msync vẫn phải quét toàn bộ chỉ mục; sau khi phân bổ chi phí trên thời gian truyền tệp lớn từ 3–7 giây, mức tăng tốc vẫn đạt 1.6–3.1 lần, nhưng thời gian tuyệt đối đã bị chi phối bởi quá trình duyệt chỉ mục.

#### Nút thắt cổ chai và mô phỏng

Sử dụng `tc netem` để tiêm RTT 100 ms và mất gói ngẫu nhiên (mỗi hướng 1%) giữa hai không gian mạng trên cùng một máy, nhằm cách ly nhiễu từ mạng công cộng và tái hiện nút thắt cổ chai:

| Thí nghiệm                                   | Kết quả                                                  | Kết luận                              |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% mất gói, 10 / 16 MSS                     | 1.55 s / 1.46 s                                          | 16 MSS nhanh hơn 6%, vẫn nhanh hơn rsync 1.58 lần |
| 0% mất gói, 20 / 32 MSS                     | 1.41 s / 1.34 s                                          | Liên kết sạch sẽ nhanh hơn, nhưng xem hai trường hợp dưới đây |
| 32 MSS + lỗ đen trên đường truyền            | PMTUD giảm xuống 0.26 s → khoảng 3 s                     | Sau khi thêm ping xác nhận gói nhỏ, thời gian trở lại 0.26 s |
| Trên 24 MSS + đa đường truyền 128 KiB        | Thử nghiệm bốn đường truyền của hio thất bại             | Truyền dữ liệu nhỏ bị dồn vào một đường truyền, không sử dụng cấu hình trên 24 MSS |
| 1% mất gói, 10 / 16 / 20 MSS                | 1.64 / 1.53 / 1.50 s                                     | 16 MSS nhanh hơn 7%                   |
| 5% mất gói, 10 / 16 / 20 MSS                | 1.82 / 1.68 / 1.97 s                                     | 20 MSS xuất hiện mất gói đột ngột, 16 MSS ổn định nhất |
| 0% mất gói, rsync cùng liên kết             | 2.31 s                                                   | 16 MSS nhanh hơn 1.58 lần            |
| 1% mất gói, rsync cùng đường truyền                        | 2.78 s                                                   | 16 MSS nhanh hơn 1.82 lần                     |
| 1% mất gói, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Khi mất gói chỉ có `highspeed` khả dụng           |
| 5% mất gói, 1 / 2 / 4 cổng                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4 cổng tối ưu nhất; 1 cổng đã chậm hơn rsync 3.64 s |
| 1% mất gói, 4 / 8 cổng                          | 1.55 s / 1.62 s                                          | 8 cổng không có lợi thế, duy trì ở 4 cổng             |
| 1% mất gói, FEC 0 / 1 / 2 gói chẵn lẻ                | 1.64 s / 3.50 s / 2.50 s; dữ liệu trực tuyến 16.7 / 30.5 / 49.7 MB | FEC không mang lại lợi ích ổn định, ngược lại bị cửa sổ và dữ liệu dư thừa làm chậm    |

Dựa vào đó đã triển khai hai thay đổi bổ trợ:

- `PmtudState` khi liên tiếp mất 3 gói lớn và không có ACK gói nhỏ gần đây sẽ chủ động gửi một gói Ping nhỏ hơn MTU; khi nhận được Pong, nó đánh dấu đường truyền đó là "có thể truyền gói nhỏ", giúp cơ chế lỗ đen nhanh chóng quay lại mà không còn phụ thuộc vào lưu lượng gói nhỏ ở lớp ứng dụng. Trước khi sửa, 32 MSS đã kéo thời gian quay lại của `mixed_traffic_blackhole` từ 0.26 s lên khoảng 3 s, sau khi sửa đã trở lại 0.26 s, `general_loss` cũng không bị phán đoán sai.
- `msync` sử dụng 16 MSS cho phiên đồng bộ, thư viện `mpath-core` mặc định vẫn giữ IW10 để không ảnh hưởng đến các bên gọi không đồng bộ. 20 MSS nhanh hơn khi không mất gói (1.41 s), nhưng khi mất gói 5% lại giảm xuống 1.97 s; từ 24 MSS trở lên sẽ khiến truyền tải 128 KiB dồn vào một đường truyền. 16 MSS nhanh hơn 6%/7%/8% tương ứng ở mức mất gói 0/1/5%, đồng thời bốn đường truyền vẫn được sử dụng cân bằng.

FEC cũng bị hạ cấp tương tự: khi mất gói 1%, 1/2 gói chẵn lẻ đã tăng dữ liệu trực tuyến lên 1.8/3.0 lần, nhưng thời gian hoàn thành ngược lại tăng từ 1.64 s lên 3.50/2.50 s; trong mã hiện tại không có phạm vi sử dụng ổn định, do đó không đưa vào tham số `--fec-parity` để tránh sử dụng sai.

Kết luận cuối cùng: `highspeed` + 4 cổng + 16 MSS là tổ hợp ổn định nhất hiện tại; cửa sổ ban đầu lớn hơn chỉ có ưu thế trên đường truyền sạch, khi gặp mất gói hoặc truyền tải nhỏ đa đường truyền sẽ bị suy giảm. Vòng này đã triển khai khả năng tái lập chuẩn (triển khai một lần chạy toàn bộ ma trận, cô lập từng đường truyền bị lỗi, lưu trữ một phần kết quả, rsync daemon thử lại) và xác nhận gói nhỏ PMTUD, không đưa vào tham số FEC.

#### A/B trên đường truyền thực tế

Trên các đường truyền công cộng, sử dụng cùng một tệp không nén 15.13 MiB để chạy luân phiên client 10 MSS và 16 MSS, mỗi nhóm 5 vòng, máy chủ giữ nguyên cùng một phiên bản, lấy `elapsed_ms` của công cụ đồng bộ:

| Đường truyền   | Trung vị 10 MSS | Trung vị 16 MSS | Trung bình nhân theo cặp | Số lần thắng |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Tỷ lệ mất gói đo được trên hai đường truyền lần lượt là 9–27% và 5–12%, cao hơn nhiều so với mức 1% trong mô phỏng, nhưng 16 MSS vẫn nhanh hơn trong 4/5 vòng, cho thấy lợi thế này không chỉ dành riêng cho đường truyền sạch. Mỗi nhóm có một vòng bị hạ cấp, đây là hiện tượng dao động của mạng công cộng, không có xu hướng liên tục.

#### A/B hướng lấy dữ liệu từ n1→c1 (2026-11)

Để tránh thiên lệch chỉ đo hướng `push`, chúng tôi cũng dùng `msync pull` và rsync daemon để thực hiện so sánh hướng lấy dữ liệu trên cùng một cặp máy chủ công cộng. Máy chủ n1 chứa 132 MiB dữ liệu (128 MiB tệp không nén `rand.bin` + 1000 tệp nhỏ 4 KiB), máy khách c1 sau mỗi vòng sẽ xóa sạch thư mục đích rồi lấy lại từ đầu; msync sử dụng 4 cổng UDP, rsync sử dụng một đường TCP duy nhất. Mỗi nhóm chạy luân phiên 3 vòng, lấy giá trị trung vị, thời gian đo bao gồm cả khởi tạo tiến trình và ghi xuống đĩa.

| Kịch bản                   | Trung vị msync | Trung vị rsync |  Tốc độ tăng |           Dữ liệu trực tuyến của msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Lấy toàn bộ 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Chỉ 1000 tệp nhỏ       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Đã có bản sao, phía xa thay đổi 1 MiB |    1078 ms |    9860 ms | 9.15x | 1.86 MB (tái sử dụng 132.4 MB) |

Ba nhận xét:

1. Lấy toàn bộ tệp lớn ổn định ở mức khoảng 3 lần, ba vòng lần lượt là 5129 / 4690 / 4846 ms, rsync là 13325 / 14611 / 15105 ms, không có vòng nào có giá trị bất thường chi phối kết luận.
2. Lợi thế với tệp nhỏ đến từ việc thiết lập kết nối và lập chỉ mục hàng loạt: rsync daemon mỗi vòng đều phải liệt kê lại và đàm phán từng tệp, trong khi msync chỉ cần một phiên để lấy toàn bộ cây thư mục, 953 ms đã gần đạt giới hạn dưới của việc duyệt thư mục cục bộ và 1000 lần `rename`.
3. Thay đổi 1 MiB chỉ truyền 1.86 MB dữ liệu trực tuyến, `reused_bytes=132414144`, cho thấy cơ chế tái sử dụng CDC đã phát huy tác dụng; mặc dù rsync cũng chỉ truyền các khối khác biệt, nhưng vẫn cần thực hiện kiểm tra băm lăn trên 128 MiB, 9.5 s chủ yếu tiêu tốn ở CPU cục bộ. Vòng đầu tiên 1574 ms cao hơn hai vòng sau 1078 / 1048 ms, đây là chi phí xây dựng lại chỉ mục khối lần đầu, ở trạng thái ổn định nên xem xét hai vòng sau.

#### Tái lập

```bash
# Ma trận có hướng đa máy chủ (triển khai một lần, bỏ qua các đường truyền bị lỗi và giữ lại một phần kết quả)
bun msync/bench/run_matrix.js

# Mô phỏng netns trên một máy: RTT 100 ms, mất gói 1%, 4 cổng
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Các mục chưa hoàn thành: `s5_inc_mid` của c1→n1 và `s2`–`s5` của sea→n1 chưa chạy xong do SSH phía đối tác hết thời gian chờ; rsync từ n1→sea có cận dưới thời gian chờ là 30 s. Những khoảng trống trên không ảnh hưởng đến kết luận “msync không chậm hơn rsync trong mọi kịch bản có thể đo được”.
