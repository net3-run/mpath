# 多路径增量文件同步工具

`msync` 是面向高延迟、随机丢包与跨网络目录分发的增量同步命令行与嵌入库。

通过 [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) 建立控制通道，在远端自动拉起接收端，经双栈公网与覆盖网四通道并发打洞建立多端口传输；打洞失败时自动回退至 [mpath-qio](https://atomgit.com/net3/mpath/tree/main/mpath-qio) 多路 TCP 聚合，并借助 DPLPMTUD 自适应探测路径 MTU。

数据面采用 FastCDC 内容分块、范围摘要比对、零 RTT 增量直推与零拷贝 `Bytes` 帧流组装，并按真实传输线速自适应 `zstd` 透传，在跨地域链路下保持较低 CPU 占用并减少重传停顿。

目录索引使用扁平排序表与前缀摘要，RBSR 摘要与切分不再依赖指针树；大文件分块、BLAKE3 根哈希与分块摘要在同一遍读盘内完成。

## 性能对比

${ ./bench/overview.md }

${ ./bench/pairwise.md }

> 单机 Criterion 微基准（macOS arm64）：64 MiB 混合负载单遍 FastCDC + BLAKE3 约 966 MiB/s；10 万条扁平索引插入约 21.1 ms（4.7 M 条/s）。

${ ./bench/local.md }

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

## 安全

直连 UDP/TCP 模式必须提供共享密钥（`--secret` 或 `--secret-file`），缺失时直接报错退出，不再静默使用内置默认值。

数据面按会话密钥派生方向性 AES-256-GCM 链路上加密，逐包校验与重放防护，篡改或伪造的控制帧在解密阶段即被拒绝。

密钥在 `Debug` 输出中脱敏，并在释放时清零。

落盘路径解析以同步根目录的文件描述符为锚点，Linux 优先使用 `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`，其余 Unix 回退逐级 `O_NOFOLLOW` 校验，阻止符号链接逃逸。

校验与后续按路径打开之间仍有并发替换窗口；要彻底消除 TOCTOU，需要把落盘读写改为全量 fd 相对操作（后续改造项）。

仅本地测试可用 `--insecure-dev-secret` 启用内置开发密钥。
库调用若未设置 `SyncConfig::session_key`，会告警并使用公开开发密钥，生产环境必须显式传入。

## 状态缓存

同步根目录下的 `.msync/` 保存分块索引与同步基线，用于跳过未改动文件。

状态文件带 16 字节完整性校验尾，写入后同步落盘并刷新父目录；掉电或截断的缓存会在加载时丢弃，按首次同步重建。

同一目录同时只允许一个写入会话：`.msync/state.lock` 由 `File::try_lock` 抢占，第二个写入者直接报错。演练模式不创建该目录。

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
- `--compress <LEVEL>`：`zstd` 压缩级别，可选 `auto`、`off`、`ultrafast`、`superfast`、`fastest`、`fast`、`balanced`、`strong`、`high`，默认 `auto`。
- `--subdir <PATH>`：将同步范围限制在相对子目录内。
- `--no-gitignore`：不读取 `.gitignore` 过滤规则。
- `--ignore-file <PATH>`：指定自定义忽略规则文件。
- `--delete`：向对端同步基线删除操作。
- `--conflict <POLICY>`：冲突裁决策略，可选 `newest` 或 `keep-both`，默认 `newest`。
- `--watch`：持续监听文件系统变更并增量同步。
- `--secret <TEXT>` / `--secret-ro` / `--secret-file <PATH>`：直连 UDP 模式共享密钥、只读权限或密钥文件路径。
- `--insecure-dev-secret`：允许内置开发密钥，仅供本地测试。
- `--json`：以 JSON 格式输出传输遥测结果。
- `-V`, `--version`：显示版本信息。

## 性能评测明细

${ ./bench/detail.md }
