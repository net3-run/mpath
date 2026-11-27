# 多路径增量文件同步工具

`msync` 是面向高延迟、随机丢包与跨网络目录分发的增量同步命令行与嵌入库。

通过 [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) 建立控制通道，在远端自动拉起接收端，经双栈公网与覆盖网四通道并发打洞建立多端口传输；打洞失败时自动回退至 [mpath-qio](https://atomgit.com/net3/mpath/tree/main/mpath-qio) 多路 TCP 聚合，并借助 DPLPMTUD 自适应探测路径 MTU。

数据面采用 FastCDC 内容分块、范围摘要比对、零 RTT 增量直推与零拷贝 `Bytes` 帧流组装，并按真实传输线速自适应 `zstd` 透传，在跨地域链路下保持较低 CPU 占用并减少重传停顿。

## 性能对比

<!-- BENCH_SUMMARY_START -->

跨 7 组真实公网链路（4 端口 UDP 聚合，对比 `rsync`；超时链路按超时下界计入同口径几何平均 `≥`）：

![msync 多主机公网传输性能对比](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| 测试场景                 | msync (s) |   rsync -a (s) | rsync -az (s) | 相对 -a 加速 | 相对 -az 加速 |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |      3.24 | ≥10.83 (1超时) |             - |       ≥3.34x |             - |
| 可压缩单文件 `.tar`      |      2.62 |  ≥8.67 (1超时) | ≥6.09 (1超时) |       ≥3.31x |        ≥2.33x |
| 2290 个解压小文件        |      2.51 | ≥10.68 (2超时) | ≥6.49 (1超时) |       ≥4.26x |        ≥2.59x |
| 尾部增量 +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| 中间增量 +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |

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
# 远端监听多端口 UDP 服务（支持固定起始端口，也支持 :0 由操作系统分配并跨会话固定随机端口）
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret

# 客户端只需传入单个入口 host:port，在 1-RTT 握手阶段自动扩展到服务端全部端口（也可用 host:p1,p2,... 显式指定）
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# 探测本机 NAT 类型与双栈/覆盖网候选地址（支持 --json 输出）
msync probe
msync probe --json
```

### 嵌入库调用

```rust
//! 演示在单线程 `qio` 运行时中使用 `StandaloneSecretAuth`、`bind_listener`、`serve_conn` 与 `run_pull` 进行本地回环拉取同步。

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};
use qio::{Runtime, spawn_local};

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
- `--tcp-only`：跳过 UDP 打洞，直接经 SSH 控制协调启用 [mpath-qio](https://atomgit.com/net3/mpath/tree/main/mpath-qio) 多路 TCP 聚合。
- `--ports <N>`：聚合的并发 UDP 多路径端口数量（范围 `1..=8`，默认 `4`）。
- `--tcp-conns <N>`：TCP 回退或 `--tcp-only` 模式下的并发 TCP 连接数量（范围 `1..=6`，默认 `3`；共享单个操作系统分配并固定的随机监听端口）。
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

评测时间：2026-11-27T04:28:40.131Z；每组测试均在传输前后校验全量 SHA256 一致性。

### local->sea（rsync 通道：ssh）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     3.454 | 16.63 MiB |       40.59 |   8796 | 28.15% |        3.254 |             - |
| 可压缩单文件 `.tar`      |     1.001 |  4.54 MiB |       38.23 |   2299 | 52.13% |        4.521 |         0.838 |
| 2290 个解压小文件        |     1.012 |  3.88 MiB |       32.35 |    545 | 17.11% |        4.042 |         0.904 |
| 尾部增量 +64 KiB         |     0.463 |  77.8 KiB |        1.39 |      0 |  0.00% |        0.851 |         0.553 |
| 中间增量 +64 KiB         |     0.352 |  37.1 KiB |        0.88 |      0 |  0.00% |        0.556 |         0.532 |

### c1->n1（rsync 通道：ssh）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     1.649 | 16.63 MiB |      119.71 |   1756 |  4.49% |        5.534 |             - |
| 可压缩单文件 `.tar`      |     1.284 |  4.54 MiB |       47.24 |      0 |  0.00% |        2.911 |         2.271 |
| 2290 个解压小文件        |     1.462 |  3.93 MiB |       33.85 |      0 |  0.00% |        3.483 |         1.960 |
| 尾部增量 +64 KiB         |     1.536 |  78.9 KiB |        1.32 |      0 |  0.00% |        1.769 |         1.763 |
| 中间增量 +64 KiB         |     1.008 |  37.5 KiB |        0.59 |      0 |  0.00% |        1.748 |         2.402 |

### c1->sea（rsync 通道：daemon）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     3.926 | 16.63 MiB |       40.58 |    663 |  6.94% |       17.361 |             - |
| 可压缩单文件 `.tar`      |     6.092 |  4.54 MiB |        6.79 |    322 | 11.55% |       17.550 |        11.437 |
| 2290 个解压小文件        |     3.393 |  3.95 MiB |       11.38 |    212 | 13.58% |       13.139 |        12.848 |
| 尾部增量 +64 KiB         |     2.859 |  77.8 KiB |        0.27 |     11 | 12.78% |        7.732 |        10.951 |
| 中间增量 +64 KiB         |     1.777 |  37.5 KiB |        0.24 |      2 |  2.14% |        6.700 |         7.191 |

### c2->n1（rsync 通道：daemon）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     2.466 | 16.63 MiB |       85.72 |     60 |  0.00% |       13.237 |             - |
| 可压缩单文件 `.tar`      |     1.570 |  4.54 MiB |       39.06 |      0 |  0.00% |        8.224 |        10.285 |
| 2290 个解压小文件        |     2.061 |  3.95 MiB |       23.35 |      0 |  0.00% |       11.963 |         9.271 |
| 尾部增量 +64 KiB         |     1.411 |  77.8 KiB |        0.91 |      0 |  0.00% |       12.039 |        11.979 |
| 中间增量 +64 KiB         |     1.325 |  37.5 KiB |        0.48 |      0 |  0.00% |        8.393 |         8.842 |

### c2->sea（rsync 通道：daemon）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     4.185 | 16.63 MiB |       39.09 |    877 |  7.38% |       22.430 |             - |
| 可压缩单文件 `.tar`      |     4.360 |  4.54 MiB |       12.31 |    324 | 16.72% |       10.131 |         7.993 |
| 2290 个解压小文件        |     4.075 |  3.93 MiB |        9.52 |    196 |  3.08% |  >30s (超时) |        11.439 |
| 尾部增量 +64 KiB         |     2.654 |  77.8 KiB |        0.40 |      7 |  4.24% |        7.727 |         8.533 |
| 中间增量 +64 KiB         |     4.153 |  37.5 KiB |        0.09 |      8 | 12.50% |        7.283 |         6.706 |

### n1->sea（rsync 通道：daemon）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     4.879 | 16.63 MiB |       33.60 |    752 |  5.68% |  >30s (超时) |             - |
| 可压缩单文件 `.tar`      |     5.230 |  4.54 MiB |        9.48 |    308 |  5.04% |  >30s (超时) |   >30s (超时) |
| 2290 个解压小文件        |     5.028 |  3.94 MiB |        7.64 |    363 | 18.64% |  >30s (超时) |   >30s (超时) |
| 尾部增量 +64 KiB         |     3.745 |  78.9 KiB |        0.36 |     10 |  2.56% |        6.884 |         5.211 |
| 中间增量 +64 KiB         |     2.250 |  37.5 KiB |        0.19 |      1 |  1.56% |        9.724 |         4.987 |

### sea->n1（rsync 通道：daemon）

| 场景                     | msync (s) |  线传输量 | 速率 (Mbps) | 重传数 | 丢包率 | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |     3.354 | 16.63 MiB |       43.27 |      0 |  0.00% |        6.266 |             - |
| 可压缩单文件 `.tar`      |     3.009 |  4.54 MiB |       13.79 |      0 |  0.00% |        6.375 |         5.793 |
| 2290 个解压小文件        |     2.921 |  3.95 MiB |       11.87 |      0 |  0.00% |        7.944 |         6.678 |
| 尾部增量 +64 KiB         |     1.673 |  77.8 KiB |        0.41 |      0 |  0.00% |        5.175 |         3.767 |
| 中间增量 +64 KiB         |     1.476 |  37.5 KiB |        0.23 |      0 |  0.00% |        4.878 |         3.764 |

### 不卡模式与拉取验证

- `--cc smooth` `local->sea`：`s1_incomp.tar.xz` 耗时 `3.255s`，线传输 `16.63 MiB`，SHA256 一致。
- `--cc smooth` `c1->n1`：`s1_incomp.tar.xz` 耗时 `1.642s`，线传输 `16.63 MiB`，SHA256 一致。
- `pull` `local<-sea`：`s1_incomp.tar.xz` 耗时 `1.030s`，速率 `136.06 Mbps`，SHA256 一致。

<!-- BENCH_DETAIL_END -->
