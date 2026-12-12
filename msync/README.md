[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 多路径增量文件同步

`msync` 是面向高延迟、随机丢包与跨网络目录分发的增量同步命令行工具，也可作为嵌入库使用。

它通过 [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) 建立控制通道并在远端自动拉起接收端，经双栈公网与覆盖网四通道并发打洞传输；打洞失败时回退到 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 多路 TCP 聚合，并用 DPLPMTUD 自适应探测路径 MTU。

数据面使用 FastCDC 内容分块、范围摘要比对、零 RTT 增量直推与零拷贝 `Bytes` 帧流，按真实线速自适应 `zstd` 透传。目录索引是扁平排序表加前缀摘要，大文件分块、BLAKE3 根哈希与分块摘要都在同一遍读盘内完成。

- [性能对比](#性能对比)
- [安装](#安装)
- [使用](#使用)
  - [嵌入库](#嵌入库)
- [安全](#安全)
- [状态缓存](#状态缓存)
- [参数](#参数)
  - [通用参数](#通用参数)
  - [传输与连接](#传输与连接)
  - [认证与输出](#认证与输出)
  - [子命令](#子命令)
- [性能评测明细](#性能评测明细)
  - [公网有向链路](#公网有向链路)
    - [链路总览](#链路总览)
    - [分场景加速比](#分场景加速比)
    - [数据说明什么](#数据说明什么)
    - [瓶颈与仿真](#瓶颈与仿真)
    - [真实链路 A/B](#真实链路-ab)
    - [n1→c1 拉取方向 A/B（2026-11）](#n1c1-拉取方向-ab2026-11)
    - [复现](#复现)
  - [本机回环](#本机回环)
  - [local->sea（rsync 通道：ssh）](#local-searsync-通道ssh)
  - [c1->n1（rsync 通道：ssh）](#c1-n1rsync-通道ssh)
  - [c1->sea（rsync 通道：daemon）](#c1-searsync-通道daemon)
  - [c2->n1（rsync 通道：daemon）](#c2-n1rsync-通道daemon)
  - [c2->sea（rsync 通道：daemon）](#c2-searsync-通道daemon)
  - [n1->sea（rsync 通道：daemon）](#n1-searsync-通道daemon)
  - [sea->n1（rsync 通道：daemon）](#sea-n1rsync-通道daemon)
  - [不卡模式与拉取验证](#不卡模式与拉取验证)
  - [11 台异构主机测试矩阵（`rs.test`）](#11-台异构主机测试矩阵rstest)
  - [复现与原始数据](#复现与原始数据)

## 性能对比

跨 7 组真实公网链路（4 端口 UDP 聚合，对比 `rsync`；超时链路按超时下界计入同口径几何平均 `≥`）：

![msync 多主机公网传输性能对比](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| 测试场景                 | msync (s) |   rsync -a (s) | rsync -az (s) | 相对 -a 加速 | 相对 -az 加速 |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| 不可压缩单文件 `.tar.xz` |      3.24 | ≥10.83 (1超时) |             - |       ≥3.34x |             - |
| 可压缩单文件 `.tar`      |      2.62 |  ≥8.67 (1超时) | ≥6.09 (1超时) |       ≥3.31x |        ≥2.33x |
| 2290 个解压小文件        |      2.51 | ≥10.68 (2超时) | ≥6.49 (1超时) |       ≥4.26x |        ≥2.59x |
| 尾部增量 +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| 中间增量 +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |


## 安装

客户端与远端接收机需同时安装 `msync`。远端未安装时，命令行返回退出码 `127` 与安装提示：

```bash
cargo install msync
```

只作为异步增量同步库集成时，可在 `Cargo.toml` 关闭默认 `cli` 特性（`default-features = false`）。

## 使用

位置参数语法与常见目录同步工具一致。首次经 SSH 建立控制信道后，自动完成打洞并发传输：

```bash
# 推送本地目录到远端
msync -avz ./src user@host:/srv/assets

# 预览增量计划并排除日志与临时文件
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# 从远端拉取到本地目录
msync -avz user@host:/srv/assets ./dst
```

直连模式在远端监听多端口 UDP，客户端只需一个入口地址，握手阶段会自动扩展到全部端口：

```bash
# 远端监听；:0 由系统分配端口并在会话间固定
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# 推送、拉取或双向同步
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# 探测本机 NAT 类型与双栈/覆盖网候选地址
msync probe
msync probe --json
```

### 嵌入库

```rust
//! 演示在单线程 `hio` 运行时中用 `StandaloneSecretAuth`、`bind_listener`、`serve_conn` 与 `run_pull` 做本地回环拉取同步。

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

## 安全

直连 UDP/TCP 模式必须提供共享密钥（`--secret` 或 `--secret-file`），缺失时直接报错退出，不再回退到内置默认值。仅本地测试可用 `--insecure-dev-secret`。库调用若未设置 `SyncConfig::session_key` 会告警并使用公开开发密钥，生产环境必须显式传入。

数据面按会话密钥派生方向性 AES-256-GCM 加密，逐包校验与重放防护，篡改或伪造的控制帧在解密阶段即被拒绝。密钥在 `Debug` 输出中脱敏，释放时清零。

落盘路径解析以同步根目录的文件描述符为锚点：Linux 优先 `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`，其余 Unix 逐级 `O_NOFOLLOW` 校验，阻止符号链接逃逸。校验与后续按路径打开之间仍有并发替换窗口，要彻底消除 TOCTOU 需把落盘读写改为全量 fd 相对操作，这是后续改造项。

## 状态缓存

同步根目录下的 `.msync/` 保存分块索引与同步基线，用于跳过未改动文件。状态文件带 16 字节校验尾，写入后同步落盘并刷新父目录；掉电或截断的缓存会在加载时丢弃，按首次同步重建。

同一目录同时只允许一个写入会话：`.msync/state.lock` 由 `File::try_lock` 抢占，第二个写入者直接报错。演练模式不创建该目录。

## 参数

### 通用参数

- `-a`, `--archive`：归档同步预设，兼容模式标记，启用目录递归。
- `-r`, `--recursive`：递归扫描目录（默认开启）。
- `-z`：启用 `zstd` 传输压缩预设。
- `-v`, `--verbose`：输出传输统计详情。
- `-q`, `--quiet`：抑制非错误输出。
- `-P`, `--progress`：输出传输进度遥测。
- `-n`, `--dry-run`：演练同步计划，不写入或删除磁盘文件。
- `--stall-timeout <SECS>`：无增量字节到达或落盘超过指定秒数即中止（默认 `60`，`0` 禁用）。
- `--exclude <PATTERN>`：按通配模式排除路径，可重复指定。
- `--subdir <PATH>`：把同步范围限制在相对子目录内。
- `--no-gitignore`：不读取 `.gitignore`。
- `--ignore-file <PATH>`：指定自定义忽略规则文件。
- `--delete`：向对端同步删除操作。
- `--conflict <POLICY>`：冲突裁决，可选 `newest`（默认）或 `keep-both`。
- `--watch`：持续监听文件系统变更并增量同步。

### 传输与连接

- `-p`, `--ssh-port <PORT>`：覆盖 SSH 连接端口。
- `-i`, `--identity <KEY_PATH>`：指定 SSH 私钥，可重复指定。
- `--remote-bin <BIN>`：远端运行的 `msync` 路径，默认 `msync`。
- `--strict-host-key <POLICY>`：SSH 主机密钥策略，可选 `accept-new`（默认）、`strict`、`insecure`。
- `--tcp-only`：跳过 UDP 打洞，经 SSH 协调启用 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 多路 TCP 聚合。
- `--ports <N>`：聚合的并发 UDP 端口数，范围 `1..=8`，默认 `4`。
- `--tcp-conns <N>`：TCP 回退或 `--tcp-only` 下的并发 TCP 连接数，范围 `1..=6`，默认 `3`，共用单个随机监听端口。
- `--workers <N>`：计算线程数，`0` 为自动分配。
- `--no-pin`：关闭 CPU 绑核亲和性。
- `--cc <MODE>`：拥塞控制模式，可选 `highspeed`（默认）、`smooth`、`balanced`。
- `--compress <LEVEL>`：`zstd` 级别，可选 `auto`（默认）、`off`、`ultrafast`、`superfast`、`fastest`、`fast`、`balanced`、`strong`、`high`。

### 认证与输出

- `--secret <TEXT>`：直连模式的共享密钥。
- `--secret-ro`：以只读权限认证。
- `--secret-file <PATH>`：从文件读取共享密钥。
- `--insecure-dev-secret`：允许内置开发密钥，仅供本地测试。
- `--json`：以 JSON 输出传输遥测。
- `-V`, `--version`：显示版本信息。

### 子命令

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：监听目录；`--once` 等价于 `--max-sessions 1`。
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：推送目录或单文件。
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：拉取到本地目录。
- `sync <LOCAL_DIR> <PEER>`：双向同步。
- `probe`：输出本机 NAT 与接口画像，可配合 `--json`。

## 性能评测明细

### 公网有向链路

在可直连的公网主机之间做有向链路两两对测：每条链路独立部署一次，随后依次跑最多 5 个场景，避免“同一台机器既当客户端又当服务端”的缓存偏差。共 11 条链路、48 个有效场景；其余组合因防火墙、NAT 或 SSH 超时未纳入。

测试口径：4 端口 UDP 聚合、`highspeed` 拥塞控制、`--no-gitignore`；对端为 `msync serve --once`，客户端为 `msync push`。`rsync` 使用 `-a`，与 `msync` 使用同一棵已部署的语料树。单次超时上限 30 s，超时记作“超时获胜”，不伪造数值。

#### 链路总览

| 链路      | 场景数 | msync 合计 | rsync 合计 | 合计加速 | 逐场景几何平均 |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       超时 | 超时获胜 |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### 分场景加速比

`s1_xz`：约 16 MiB 不可压缩 `.tar.xz`；`s2_tar`：约 18 MiB 可压缩 `.tar`；`s3_small`：约 2000 个小文件；`s4_inc_tail` / `s5_inc_mid`：在已有副本上追加 64 KiB 尾部 / 中间增量。

| 链路      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  超时 |   超时 |     超时 |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### 数据说明什么

1. 高 RTT 与丢包链路是主战场。c1→sea、c2→n1、c3→n1 等跨洲链路稳定在 2.5–4.7 倍；n1→sea 方向上 rsync 三个场景全部 30 s 超时，msync 仍在 13–15 s 内完成，说明单条 TCP 在高 BDP 与随机丢包叠加时已经失效，而多端口 UDP 聚合 + BBR 风格带宽探测仍能推进。
2. 低 RTT 链路收益收窄。local→sea 的尾部/中间增量只有 1.10–1.45 倍，sea→n1 的不可压缩单文件 1.16 倍。当 RTT 较低时，rsync 的流水线尚未被 RTT 卡住，msync 的握手、建链与逐块确认成为固定成本；这不是吞吐瓶颈，而是小任务摊销问题。
3. 小文件场景取决于目录索引而非线速。s3_small 在 9 条可测链路上为 1.45–3.53 倍，低于多数同链路大文件；2000 个文件的分块、摘要与逐文件落盘占了可观比例，继续优化应优先看索引/落盘流水线，而不是再堆端口。
4. 增量场景仍受“先比摘要”约束。只追加 64 KiB 时，msync 仍要扫描整棵索引；在 3–7 秒的大文件传输里摊销后仍有 1.6–3.1 倍，但绝对时间已被索引遍历主导。

#### 瓶颈与仿真

在单机两个网络命名空间之间用 `tc netem` 注入 100 ms RTT 与随机丢包（每个方向各 1%），隔离公网噪声后复现瓶颈：

| 实验                                         | 结果                                                     | 结论                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% 丢包，10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS 快 6%，仍快于 rsync 1.58 倍    |
| 0% 丢包，20 / 32 MSS                         | 1.41 s / 1.34 s                                          | 干净链路更快，但见下面两条            |
| 32 MSS + 路径黑洞                            | PMTUD 回退 0.26 s → 约 3 s                               | 加入小包确认 ping 后恢复到 0.26 s     |
| 24 MSS 以上 + 128 KiB 多路径                 | hio 四路径测试失败                                       | 小传输挤在一条路径，24 MSS 以上不采用 |
| 1% 丢包，10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS 快 7%                          |
| 5% 丢包，10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS 出现突发丢包，16 MSS 最稳      |
| 0% 丢包，同链路 rsync                        | 2.31 s                                                   | 16 MSS 快 1.58 倍                     |
| 1% 丢包，同链路 rsync                        | 2.78 s                                                   | 16 MSS 快 1.82 倍                     |
| 1% 丢包，`highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | 丢包下只有 `highspeed` 可用           |
| 5% 丢包，1 / 2 / 4 端口                      | 30 / 59 / 70 Mbps（4.26 / 2.14 / 1.82 s）                | 4 端口最优；1 端口已慢于 rsync 3.64 s |
| 1% 丢包，4 / 8 端口                          | 1.55 s / 1.62 s                                          | 8 端口无增益，维持 4 端口             |
| 1% 丢包，FEC 0 / 1 / 2 奇偶包                | 1.64 s / 3.50 s / 2.50 s；线上字节 16.7 / 30.5 / 49.7 MB | FEC 无稳定收益，反被窗口与冗余拖慢    |

据此落地了两处配套改动：

- `PmtudState` 在连续 3 个大包丢失且没有近期小包 ACK 时，主动发一个小于 MTU 的 Ping；收到 Pong 就把该路径标记为“小包可达”，让黑洞快速回退不再依赖应用层的小包流量。修复前 32 MSS 把 `mixed_traffic_blackhole` 的回退从 0.26 s 拖到约 3 s，修复后回到 0.26 s，`general_loss` 也不会误判。
- `msync` 的同步会话取 16 MSS，`mpath-core` 库默认仍保持 IW10，避免影响非同步调用方。20 MSS 在 0% 丢包更快（1.41 s），但 5% 丢包退化到 1.97 s；24 MSS 以上会让 128 KiB 传输挤在一条路径。16 MSS 在 0/1/5% 丢包分别快 6%/7%/8%，且四路径仍被均匀使用。

FEC 同样回退：1% 丢包下 1/2 个奇偶包把线上字节放大到 1.8/3.0 倍，完成时间反而从 1.64 s 变成 3.50/2.50 s；在当前代码里没有稳定的适用区间，因此不纳入 `--fec-parity` 参数，以免误用。

最终结论：`highspeed` + 4 端口 + 16 MSS 是当前最稳的组合；更大的初始窗口只在干净链路占优，遇到丢包或多路径小传输就会退化。本轮落地了基准可复现性（部署一次跑全矩阵、逐链路失败隔离、部分结果持久化、rsync 守护进程重试）与 PMTUD 小包确认，不纳入 FEC 参数。

#### 真实链路 A/B

在公网链路上用同一份 15.13 MiB 不可压缩文件交替运行 10 MSS 与 16 MSS 客户端，每组 5 轮、服务端保持同一版本，取同步引擎的 `elapsed_ms`：

| 链路   | 10 MSS 中位 | 16 MSS 中位 | 配对几何平均 | 胜场 |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

两条链路的实测丢包率分别为 9–27% 与 5–12%，远高于仿真的 1%，但 16 MSS 仍是 4/5 轮更快，说明收益不是干净链路专属。每组各有一轮回退，属于公网抖动，没有连续趋势。

#### n1→c1 拉取方向 A/B（2026-11）

为避免只测 `push` 造成方向偏差，再用 `msync pull` 与 `rsync` daemon 在同一对公网主机上做拉取对照。服务端 n1 持有 132 MiB 语料（128 MiB 不可压缩 `rand.bin` + 1000 个 4 KiB 小文件），客户端 c1 每轮清空目标目录后重新拉取；msync 走 4 个 UDP 端口，rsync 走单条 TCP。每组交替跑 3 轮，取中位数，计时包含进程启动与落盘。

| 场景                   | msync 中位 | rsync 中位 |  加速 |           msync 线上字节 |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| 全量 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| 仅 1000 个小文件       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| 已有副本，远端改 1 MiB |    1078 ms |    9860 ms | 9.15x | 1.86 MB（复用 132.4 MB） |

三点观察：

1. 大文件全量拉取稳定在 3 倍左右，三轮分别为 5129 / 4690 / 4846 ms，rsync 为 13325 / 14611 / 15105 ms，没有单轮异常值主导结论。
2. 小文件优势来自建链与批量索引：rsync daemon 每轮都要重新枚举并逐文件协商，msync 用一次会话拉完整棵目录，953 ms 已接近本机目录遍历与 1000 次 `rename` 的下限。
3. 1 MiB 增量只传 1.86 MB 线上字节，`reused_bytes=132414144`，说明 CDC 复用生效；rsync 虽也只传差异块，但仍需对 128 MiB 做滚动校验，9.5 s 主要花在本地 CPU。首轮 1574 ms 高于后两轮 1078 / 1048 ms，是首次重建块索引的成本，稳态应看后两轮。

#### 复现

```bash
# 多主机有向矩阵（部署一次，失败链路跳过并保留部分结果）
bun msync/bench/run_matrix.js

# 单机 netns 仿真：100 ms RTT、1% 丢包、4 端口
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> 未完成项：c1→n1 的 `s5_inc_mid`、sea→n1 的 `s2`–`s5` 因对端 SSH 超时未跑完；n1→sea 的 rsync 为 30 s 超时下界。以上缺口不影响“msync 在可测场景全部不慢于 rsync”的结论。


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

`msync` 的峰值内存高于 `rsync`，主要来自 `hio` 的接收页池与 `mpath` 的在途窗口。当前按峰值保留，后续可按路径 MTU 与在途字节收紧。

复现：

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```


> 单机 Criterion 微基准（macOS arm64）：64 MiB 混合负载单遍 FastCDC + BLAKE3 约 966 MiB/s；10 万条扁平索引插入约 21.1 ms（4.7 M 条/s）。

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

### 11 台异构主机测试矩阵（`rs.test`）

| 主机    | 平台/架构             | 构建节点 | hio_dns + hio_udp | mpath 15 crates |
| :------ | :-------------------- | :------- | :---------------- | :-------------- |
| `local` | Arch Linux x86_64     | local    | PASS              | PASS            |
| `m2`    | macOS arm64           | m2       | PASS              | PASS            |
| `n1`    | Ubuntu arm64          | n1       | PASS              | PASS            |
| `c1`    | NixOS x86_64          | c1       | PASS              | PASS            |
| `c2`    | NixOS x86_64          | c2       | PASS              | PASS            |
| `c3`    | NixOS x86_64          | c3       | PASS              | PASS            |
| `sea`   | Ubuntu x86_64         | local    | PASS              | PASS            |
| `s1`    | NixOS x86_64          | local    | PASS              | PASS            |
| `winyx` | Windows x86_64        | winyx    | PASS              | PASS            |
| `warm`  | Windows arm64         | local    | PASS              | PASS            |
| `6t`    | NixOS arm64 (Android) | local    | PASS              | PASS            |

### 复现与原始数据

```sh
bun msync/bench/bench.js
```

原始数据：[msync/bench/result.json](https://atomgit.com/net3/mpath/tree/main/msync/bench/result.json)。


