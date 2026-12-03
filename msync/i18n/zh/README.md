# 多路径增量文件同步

`msync` 是面向高延迟、随机丢包与跨网络目录分发的增量同步命令行工具，也可作为嵌入库使用。

它通过 [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) 建立控制通道并在远端自动拉起接收端，经双栈公网与覆盖网四通道并发打洞传输；打洞失败时回退到 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 多路 TCP 聚合，并用 DPLPMTUD 自适应探测路径 MTU。

数据面使用 FastCDC 内容分块、范围摘要比对、零 RTT 增量直推与零拷贝 `Bytes` 帧流，按真实线速自适应 `zstd` 透传。目录索引是扁平排序表加前缀摘要，大文件分块、BLAKE3 根哈希与分块摘要都在同一遍读盘内完成。

## 性能对比

${ ./bench/overview.md }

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

${ ./bench/pairwise.md }

${ ./bench/local.md }

> 单机 Criterion 微基准（macOS arm64）：64 MiB 混合负载单遍 FastCDC + BLAKE3 约 966 MiB/s；10 万条扁平索引插入约 21.1 ms（4.7 M 条/s）。

${ ./bench/detail.md }
