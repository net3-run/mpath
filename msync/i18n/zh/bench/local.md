### 本机回环

回环链路没有网络时延与丢包，用于观察协议、哈希与磁盘开销。测试机为 Apple M2 Max（12 核，64 GiB），macOS 27.0.1；`msync` 以 `serve` 与 `sync` 四端口 UDP 回环运行，`rsync 3.5.2` 执行本机目录复制。每组交替运行 5 次取中位，传输前后校验全量 SHA-256，关闭调试日志。

`rsync` 增量使用 `--no-whole-file --modify-window=-1`，避免默认秒级修改时间漏判亚秒改写；`rsync` 使用 `--delete`，`msync` 使用 `--no-gitignore` 与 `rsync` 对齐完整目录。

全量同步：

| 场景           | 文件数 |   数据量 |   msync | rsync -a | 耗时比 |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| 单文件混合负载 |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| 小文件         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| 源码仓库       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate 源       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

峰值内存：

| 场景           |   msync |   rsync |
| :------------- | ------: | ------: |
| 单文件混合负载 | 568 MiB | 9.2 MiB |
| 小文件         |  26 MiB | 9.3 MiB |
| 源码仓库       |  74 MiB |  10 MiB |
| crate 源       |  85 MiB |  23 MiB |

增量同步，改写最大文件中的 4 KiB，单文件场景另改写 1 MiB：

| 场景           |        变更量 |   msync | rsync -a | 耗时比 |
| :------------- | ------------: | ------: | -------: | -----: |
| 单文件混合负载 | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| 源码仓库       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate 源       |         4 KiB |   72 ms |   199 ms |  2.76x |

单文件全量场景中，`msync` 稳态线传输量约 539 MiB，`rsync` 传输原始 1153 MiB；可压缩文本经 zstd 后大幅缩小，不可压缩随机段基本保持原大小。增量场景 `msync` 仅传输 24 至 62 KiB 的分块摘要与变更块，其余分块从本地旧文件复用。

回环带宽充足且时延接近零，`rsync` 的本机增量重建已经足够快，因此单文件增量 `msync` 慢于 `rsync`。公网链路的增量瓶颈是往返时延而非本地磁盘，此时 `msync` 的按块传输与本地复用更占优，见上节真实公网数据。

`msync` 的峰值内存高于 `rsync`，主要来自 `qio` 的接收页池与 `mpath` 的在途窗口。当前按峰值保留，后续可按路径 MTU 与在途字节收紧。

复现：

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
