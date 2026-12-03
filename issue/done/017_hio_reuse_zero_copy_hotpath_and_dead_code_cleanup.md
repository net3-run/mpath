# Issue 017: 深度复用 `hio`、零拷贝热路径重构与死代码清理

状态：Todo
优先级：P0

## 任务清单

1. **深度复用 `/home/winix/rs/io/hio` 基础设施**
   - `mpath-hio/src/udp.rs`：`recv_meta_from` 改用零分配 `hio::udp::UdpSock::recv_meta_from`；移除死方法 `from_std_with_id`；移除 `mpath-hio/Cargo.toml` 冗余 `libc` 依赖。
   - `mpath-hio/src/driver.rs`：消除每轮 `drive()` 堆分配 `fresh_li: Vec<VecDeque<SlabPage>>`（改为直接写入 `tx_bucket_li` 并按 dirty path 派发）；收紧 GRO 批池规模（8 × 64 KiB）。
   - `mpath-hio/src/slab.rs`：`LocalSlabPool` 在 `hio` 运行时内优先复用 `current_net_core().pool()`；`copy_from` / `prepend` 改用 `ptr::copy_nonoverlapping`；`mpath-hio/src/tcp.rs` 复用小型 RX 缓冲减少 `read_exact` 系统调用。
   - `mpath-pubip` / `mpath-doh` / `mpath-ssh` / `msync`：共享 `current_net_core()`；`mpath-pubip/src/dht/mirror.rs` 复用 `hio::req::parse_url`；`mpath-doh` 复用 `hio::dns::codec` 并清理 `mpath-doh/src/wire.rs` 与 `mpath-doh/Cargo.toml` 未使用依赖（`fastrand`, `smallvec`）；`mpath-ssh` / `msync` 用 `hio::dns::connect_happy` / `Resolver` 替换阻塞 `ToSocketAddrs`；`msync/src/pipeline/fs_io.rs` 改用 `hio::fs::set_time`（开启 `hio/ext`）；统一抽离重复的 `AbortSource::aborted()` 竞态选择帮助函数。
2. **消除热路径零填充拷贝与串行瓶颈**
   - `mpath-codec/src/lib.rs` (`encode_u32_framed`) 与 `msync/src/{slab,chunk,space}.rs` 消除 `vec![0u8; cap]` 整块清零后覆写。
   - `msync/src/engine/common/transfer.rs` 使用 `rel_to_fs_path_cached`；`msync/src/pipeline/pool.rs` 用 `ihash::HashMap<u64, ComputeOutput>` 替换 `VecDeque` O(N) 扫描；优化大文件块读取与 `ComputePool` 流水重叠。
3. **死代码与陈旧导出/文档清理**
   - 清理零生产调用方抽象：`mpath-ctl::ControlBootstrap`、`mpath-ssh::SshControlBootstrap`、`mpath-nat/src/port_map.rs`（同步更新测试与文档）。
   - 收敛 `msync/src/lib.rs` 扁平重导出，清理陈旧注释与 crate 描述（`mpath-core/Cargo.toml`, `mpath-core/src/config.rs`, `mpath-cc/src/config.rs`, `mpath-hio/src/punch.rs`）。

## 验收标准

- `./sh/clippy.sh` 零警告、`./test.sh` 全量通过、`cargo shear --color never` 无未使用依赖错误。
- `mpath-core` `core_hotpath` 与 `msync` `sync_hotpath` 微基准无退化且关键路径改善。
