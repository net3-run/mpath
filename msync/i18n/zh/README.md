# 多路径增量文件同步工具

`msync` 是面向高延迟、随机丢包与跨网络目录分发的增量同步命令行与嵌入库。

通过 [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) 建立控制通道，在远端自动拉起接收端并协商多端口并发打洞，打洞失败时自动回退至 [mpath-link-tcp](https://atomgit.com/net3/mpath/tree/main/mpath-link-tcp) 多路聚合成帧。

数据面采用 FastCDC 内容分块、范围摘要比对、零 RTT 增量直推与零拷贝 `Bytes` 帧流组装，并按真实传输线速自适应 `zstd` 透传，在跨地域链路下保持较低 CPU 占用并减少重传停顿。

## 性能对比

<!-- BENCH_SUMMARY_START -->

跨 5 组真实公网链路（4 端口 UDP 聚合，对比 `rsync`；超时链路按超时下界计入同口径几何平均 `≥`）：

![msync 多主机公网传输性能对比](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| 测试场景                 | msync (s) |   rsync -a (s) | rsync -az (s) | 相对 -a 加速 | 相对 -az 加速 |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |      6.82 | ≥10.62 (2超时) |             - |       ≥1.56x |             - |
| 可压缩单文件 `.tar`      |      2.65 |  ≥8.63 (2超时) | ≥3.96 (1超时) |       ≥3.25x |        ≥1.49x |
| 2223 个解压小文件        |      2.62 |  ≥9.19 (2超时) | ≥8.81 (2超时) |       ≥3.50x |        ≥3.36x |
| 尾部增量 +64 KiB         |      1.58 |           4.30 |          2.64 |        2.71x |         1.66x |
| 中间增量 +64 KiB         |      1.12 |           2.27 |          2.48 |        2.02x |         2.21x |

<!-- BENCH_SUMMARY_END -->

## 安装

客户端与远端接收机需同时安装 `msync`（远端未安装时命令行会返回退出码 `127` 与安装提示）：

```bash
cargo install msync
```

若仅作为无 CLI 依赖的异步增量同步库集成，可在 `Cargo.toml` 中关闭默认 `cli` 特性（`default-features = false`）。

## 使用

### 通过远程主机增量同步

支持与常见目录同步工具一致的位置参数语法，首次通过 SSH 建立控制信道后自动完成打洞并发传输：

```bash
# 推送本地目录到远端
msync -avz ./src user@host:/srv/assets

# 预览增量计划（不修改磁盘状态）并排除日志与临时文件
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# 从远端拉取到本地目录
msync -avz user@host:/srv/assets ./dst
```

### 直连监听与子命令

```bash
# 远端监听多端口 UDP 服务
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret

# 客户端直连推送、拉取或双向合并
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret
```

### 嵌入库调用

```rust
//! Demonstrates a standalone loopback pull session using `StandaloneSecretAuth`,
//! `bind_listener`, `serve_conn`, and `run_pull` on a single-threaded `compio` runtime.

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use compio::runtime::{Runtime, spawn};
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

    let srv_task = spawn(async move { serve_conn(listener, srv_cfg, srv_auth).await });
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

## 参数

- `-a`, `--archive`：归档同步预设（兼容模式标记，启用目录递归）。
- `-r`, `--recursive`：递归扫描目录（默认开启）。
- `-z`：启用 `zstd` 传输压缩预设。
- `-v`, `--verbose`：输出传输统计详情。
- `-q`, `--quiet`：抑制非错误输出。
- `-P`, `--progress`：输出传输进度遥测。
- `-n`, `--dry-run`：演练同步计划，不写入或删除磁盘文件。
- `--exclude <PATTERN>`：按通配模式排除路径，可重复指定。
- `-p`, `--ssh-port <PORT>`：覆盖 SSH 连接端口。
- `-i`, `--identity <KEY_PATH>`：指定 SSH 私钥路径，可重复指定。
- `--remote-bin <BIN>`：覆盖远端运行的 `msync` 路径，默认 `msync`。
- `--strict-host-key <POLICY>`：SSH 主机密钥验证策略，可选 `accept-new`、`strict`、`insecure`，默认 `accept-new`。
- `--tcp-only`：跳过 UDP 打洞，直接经 SSH 控制协调启用 [mpath-link-tcp](https://atomgit.com/net3/mpath/tree/main/mpath-link-tcp) 多路聚合。
- `--ports <N>`：聚合的并发多路径端口数量，默认 `4`。
- `--workers <N>`：计算线程数量，`0` 为自动分配。
- `--no-pin`：关闭 CPU 绑核亲和性。
- `--cc <MODE>`：拥塞控制模式，可选 `highspeed`、`smooth`、`balanced`，默认 `highspeed`。
- `--compress <LEVEL>`：`zstd` 压缩级别，可选 `auto`、`off`、`fastest`、`fast`、`balanced`、`strong`，默认 `auto`。
- `--subdir <PATH>`：将同步范围限制在相对子目录内。
- `--no-gitignore`：不读取 `.gitignore` 过滤规则。
- `--ignore-file <PATH>`：指定自定义忽略规则文件。
- `--delete`：向对端同步基线删除操作。
- `--conflict <POLICY>`：冲突裁决策略，可选 `newest` 或 `keep-both`，默认 `newest`。
- `--watch`：持续监听文件系统变更并增量同步。
- `--secret <TEXT>` / `--secret-ro` / `--secret-file <PATH>`：直连 UDP 模式共享密钥、只读权限或密钥文件路径。
- `--json`：以 JSON 格式输出传输遥测结果。
- `-V`, `--version`：显示版本信息。

## 性能评测明细

<!-- BENCH_DETAIL_START -->

评测时间：2026-11-23T06:19:41.807Z；每组测试均在传输前后校验全量 SHA256 一致性。

### local->sea（rsync 通道：ssh）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     2.190 | 16.89 MiB |       64.99 |   1794 | 11.22% |        3.126 |             - |
| 可压缩单文件 `.tar`      |     0.552 |  4.10 MiB |       63.13 |      0 |  0.00% |        1.341 |         0.252 |
| 2223 个解压小文件        |     0.536 |  3.44 MiB |       54.53 |      0 |  0.00% |        0.985 |         0.432 |
| 尾部增量 +64 KiB         |     0.219 |  49.6 KiB |        1.91 |      0 |  0.00% |        0.328 |         0.221 |
| 中间增量 +64 KiB         |     0.119 |  71.9 KiB |        5.26 |      0 |  0.00% |        0.192 |         0.250 |

### c1->n1（rsync 通道：ssh）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     8.816 | 16.89 MiB |       18.51 |      0 |  0.00% |        7.815 |             - |
| 可压缩单文件 `.tar`      |     1.331 |  4.48 MiB |       42.75 |      0 |  0.00% |        4.267 |         1.534 |
| 2223 个解压小文件        |     2.079 |  3.82 MiB |       20.18 |      0 |  0.00% |        3.501 |         5.224 |
| 尾部增量 +64 KiB         |     1.799 |  50.6 KiB |        1.10 |      0 |  0.00% |        5.477 |         3.607 |
| 中间增量 +64 KiB         |     1.650 |  75.8 KiB |        0.81 |      0 |  0.00% |        1.552 |         1.960 |

### c1->sea（rsync 通道：daemon）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |    22.136 | 16.89 MiB |        6.71 |   2013 | 14.94% |  >30s (超时) |             - |
| 可压缩单文件 `.tar`      |    14.476 |  4.48 MiB |        3.29 |    460 |  6.32% |  >30s (超时) |        10.904 |
| 2223 个解压小文件        |     5.798 |  3.82 MiB |        6.06 |    463 | 14.71% |  >30s (超时) |        26.141 |
| 尾部增量 +64 KiB         |     4.512 |  50.6 KiB |        0.13 |     11 |  6.22% |       13.691 |         6.972 |
| 中间增量 +64 KiB         |     2.996 |  75.8 KiB |        0.26 |      8 | 11.32% |        6.453 |         8.411 |

### n1->sea（rsync 通道：daemon）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     8.640 | 16.89 MiB |       19.04 |   4854 | 38.65% |  >30s (超时) |             - |
| 可压缩单文件 `.tar`      |     4.445 |  4.48 MiB |        9.65 |    561 |  8.89% |  >30s (超时) |   >30s (超时) |
| 2223 个解压小文件        |     5.104 |  3.82 MiB |        7.64 |    384 |  8.93% |  >30s (超时) |   >30s (超时) |
| 尾部增量 +64 KiB         |     2.622 |  50.6 KiB |        0.21 |      2 |  2.26% |       11.129 |         5.394 |
| 中间增量 +64 KiB         |     2.211 |  75.8 KiB |        0.37 |      5 |  1.39% |        6.834 |         5.365 |

### sea->n1（rsync 通道：daemon）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     3.991 | 16.89 MiB |       36.02 |      1 |  0.80% |        6.147 |             - |
| 可压缩单文件 `.tar`      |     2.774 |  4.48 MiB |       13.81 |      0 |  0.00% |        9.279 |         7.688 |
| 2223 个解压小文件        |     3.771 |  3.81 MiB |        8.59 |      0 |  0.00% |       21.148 |   >30s (超时) |
| 尾部增量 +64 KiB         |     2.146 |  50.6 KiB |        0.20 |      0 |  0.00% |        5.355 |         4.247 |
| 中间增量 +64 KiB         |     1.378 |  75.8 KiB |        0.47 |      0 |  0.00% |        4.623 |         4.260 |

### 不卡模式与拉取验证

- `--cc smooth` `local->sea`：`s1_incomp.tar.xz` 耗时 `0.829s`，线传输 `16.89 MiB`，SHA256 一致。
- `--cc smooth` `c1->n1`：`s1_incomp.tar.xz` 耗时 `3.340s`，线传输 `16.89 MiB`，SHA256 一致。
- `pull` `local<-sea`：`s1_incomp.tar.xz` 耗时 `0.888s`，速率 `160.64 Mbps`，SHA256 一致。

<!-- BENCH_DETAIL_END -->
