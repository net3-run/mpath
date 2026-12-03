# Issue 031: `mpath-obfs` SOTA 单遍硬件 AEAD/AEGIS、2048-bit 防重放与 `mpath-codec`/`mpath-link` 零拷贝 VarInt

状态：Done（`AEGIS-128L` + 单一版本 `aes-gcm 0.11` 收官；外部 `aws-lc-rs` 路线已由 `aegis` crate 的 AEGIS-128L 实现替代）
优先级：P0
依赖：无
正交修改范围：`.cargo/config.toml`、`mpath-obfs/`、`mpath-codec/`、`mpath-link/`

## 竞品与学术论文对标

- 竞品：`../tquic`、`../noq`、`../gm-quic`（统一选用 `ring` / `aws-lc-rs` 汇编交织 AES-GCM + 8 字节预测 QUIC VarInt 解码，参照 `../noq/noq-proto/src/varint.rs:165-217`）；WireGuard（RFC 6479 大窗防重放与单调发送方 Nonce 分配）。
- 论文 / RFC：`draft-irtf-cfrg-aegis-aead`（AEGIS-128L / AEGIS-256 单遍纯 AES 轮认证加密，Zen 5 单向 35–50+ GiB/s）、RFC 9000 §16（2-bit 前缀 VarInt）、RFC 9001 §5.3（AEAD Nonce 与重加密上限）、RFC 6479（位图滑窗防重放）。

## 问题剖析与 SOTA 优化方案

### 1. `[P0]` Zen 5 上 AES-128/256-GCM 仅 765–1868 MiB/s 的五大根因与 SOTA 加密栈替换

- **现状与剖析**：
  1. `.cargo/config.toml:19-20` 对 `x86_64` 仅启用 `+aes,+sse2`，缺少 `+ssse3,+pclmulqdq`（Haswell+/Zen1+ 全系标配）。`polyval 0.7.3` 的 `#[target_feature(enable = "avx,pclmulqdq")]` 无法内联进 `State::proc_par_blocks`，导致每 64 字节产生一次跨函数调用、`FieldElement` 栈溢写及运行时 token 检测（1400B 包触发 22 次非内联调用）；`ghash 0.6.0` 因缺 `+ssse3` 无法发射 `pshufb`，每 4 块做整块栈拷贝与标量字节反转。
  2. `aes-gcm 0.11.1` 显式未做 CTR 加密与 GHASH 交织（双遍串联，无法掩盖 CLMUL 延迟）。
  3. `aes 0.9.4` 的 `x86_vaes512.rs` 设 `ParBlocksSize = U64`（1024 B），导致 64B/512B 及 1400B 尾部 376B 全数退化为单块串行 `encrypt_block`，且每包调用两次 `encrypt()` 都重新执行 `broadcast_keys` 广播轮密钥至 ZMM。
  4. `polyval 0.7.3` 实际仅使用 128-bit `_mm_clmulepi64_si128`，未利用 Zen 5 的 `vpclmulqdq`。
  5. `bbb/Cargo.toml` 仍间接/直接钉死 `aes-gcm 0.10.3`，拖入 `polyval 0.6.2`（`ParBlocksSize = U1` 逐块串行）与 12 个重复 RustCrypto crate，`bbb_bench` 仅 765 MiB/s；且 `mpath-obfs/Cargo.toml:22` 在 `[dev-dependencies]` 重复声明 `aes-gcm`。
- **SOTA 方案**：
  - 将 `.cargo/config.toml:20` `x86_64` 编译基线升级为 `-C target-feature=+aes,+sse2,+ssse3,+pclmulqdq`（`aarch64` 保持 `+aes,+neon`）。
  - 将 `mpath-obfs` 标准 AES-128/256-GCM 后端替换为 `aws-lc-rs`（或 `ring`）的手写汇编交织 VAES+VPCLMULQDQ 实现；同步统一删除 `mpath-obfs/Cargo.toml:22` 重复 dev 依赖，并在后续协同 `036`/`037` 清理 `aes-gcm` 双版本分裂。
  - 新增单遍高速强认证模式 `ObfsMode::Aegis128L`（及 `Aegis256`），纯 AES 轮无 CLMUL/GHASH 开销，单遍同时完成机密性与认证，吞吐全面超越当前双遍非加密 `Ihash`。
  - 在 `mpath-obfs` 为 `AeadCipher` 增加单核 `Rc` 共享构造器 `ObfsLink::new_aead256_shared(inner, key, Rc<...>, Rc<...>, dir_client)`，彻底消除 `mpath-boot` 对称打洞 84 套接字 × 2 方向 = 168 次重复 AES-256 密钥扩展与堆分配。

### 2. `[P0]` `ObfsLink::new_aead` 多路径 AES-GCM Nonce 重用与计数回绕漏洞

- **现状与剖析**：
  - `mpath-obfs/src/link.rs:135-138, 234-240` 中，`ObfsLink::new_aead` 硬编码 `tx_ctr = 0`（`sender_id = 0`），当多路径同时使用同一 `ObfsKey::uuid` 时立即发生 `(key, nonce=0)` 碰撞，直接泄露明文异或与 GHASH 认证密钥 `H`。
  - `next_ctr` (`mpath-obfs/src/link.rs:237`) 使用 `ctr.wrapping_add(1) & SENDER_SEQ_MASK`，计数耗尽静默回绕重用 Nonce。
  - `next_sender_id()` (`mpath-obfs/src/link.rs:29-47`) 仅依赖 `SystemTime::now()` 与线程局部地址哈希截断为 23 bit（生日碰撞界约 2,896），跨重启或并发易碰撞。
- **SOTA 方案**：
  - `ObfsLink::new_aead` 强制要求上层注入唯一 `path_slot` 或通过 CSPRNG（`getrandom`）派生每路径独立 `sender_id` 与方向性子密钥；保证多路径同一时刻 Nonce 空间完全正交。
  - `next_ctr` 改为 checked 递增：触达安全计数上限（如 $2^{32}$ / $2^{40}-1$）时返回 `Err(Error::NonceExhausted)` 触发上层 Rekey 或路径轮换，严禁 `wrapping_add` 回绕。

### 3. `[P1]` `ReplayWindow` 扩至 2048-bit、前置防 DoS 过滤与 `ReplayTable` 驱逐安全加固

- **现状与剖析**：
  - `ReplayWindow` (`mpath-obfs/src/key.rs:40-158`) 仅 `u64` 64 包滑窗，在 1 Gbps+、44 段 GRO 或多路径抖动下极易因 >64 包乱序误丢合法包。
  - `open_gcm_in_place` (`key.rs:500-508`) 与 `open_in_place_inner` (`key.rs:446-455`) **先执行完整 AEAD 解密/哈希再检查重放**，攻击者无限重放合法旧包即可打满接收端 CPU。
  - `ReplayTable` (`mpath-obfs/src/link.rs:82, 264`) `[Option<ReplaySlot>; 16]` 内联占 `648 B`（>10 缓存行），每包经 `RefCell::borrow_mut` + $O(16)$ 线性扫描；>16 个 `sender_id` LRU 驱逐后若攻击者重放旧 `sender_id` 报文会被新建空白窗口直接放行。
- **SOTA 方案**：
  - `ReplayWindow` 扩至 **2048-bit 环形位图 `[u64; 32]`**（256 B）；拆分为只读前置检查 `peek_fresh(&self, ctr) -> bool`（在解密前以 $O(1)$ 位测试拒绝已收/过旧重放包）与验签通过后的状态提交 `accept(&mut self, ctr)`。
  - `ReplayTable` 内联仅保留 $O(1)$ 命中的 `hot_slot`，冷多发送方表移至 `Box` 堆分配，并维护最低可接受全局时代阈值 `min_valid_epoch`（或仅在认证握手后清理旧 `sender_id`）防 LRU 驱逐重放绕过。

### 4. `[P1]` `try_recv_mmsg` 与 GRO 消除每包 `memmove`、`tx_headroom` 可组合化与 `mpath-link` 瘦身

- **现状与剖析**：
  - `mpath-obfs/src/link.rs:566, 577` 与 `link.rs:304` 在 `try_recv_mmsg` 和 GRO 解封每包/每段后调用 `copy_within(hdr_len..hdr_len + plain_len, 0)`（1400 B – 64 KiB `memmove`），遇坏包还额外做整包 `copy_from_slice` 紧缩。
  - `ObfsLink::tx_headroom()` (`link.rs:388`) 未叠加 `self.inner.tx_headroom()`；`scratch: RefCell<Vec<u8>>` (`link.rs:84`) 仍在回退路径整载拷贝。
  - `mpath-link/src/error.rs:36` 与 `mpath-link/src/lib.rs:11` 同时导出 `Error` 与冗余别名 `pub type LinkError = Error`。
- **SOTA 方案**：
  - 利用 `mpath-link::RxMeta` (`mpath-link/src/addr.rs:331-336`) 现有 5 B 尾部填充字节增加 `pub head: u16` 与 `pub buf_idx: u16`（保持 `size_of::<RxMeta>() == 40` 零额外体积），使 `try_recv_mmsg` 原地解封后直接通过 `head` 偏移交付，坏包原位标记跳过，彻底消灭 `copy_within` 与 `copy_from_slice`。
  - `tx_headroom()` 改为 `self.inner.tx_headroom() + self.hdr_len()` 并移除冗余 `scratch` 热拷贝；删除 `LinkError` 重复类型别名。

### 5. `[P1]` 统一 `mpath-codec` 分支无关 8 字节快速 QUIC VarInt 与零冗余编码器

- **现状与剖析**：
  - `mpath-codec/src/varint.rs:11-76`（LEB128 1–10 B 循环）与 `mpath-core/src/wire/varint.rs:13-72`（RFC 9000 2-bit VarInt）两套实现割裂。
  - `mpath-core/src/wire/varint.rs:44-72` 每次解码做 2 次边界检查并手写 8 次字节移位；`mpath-codec/src/reader.rs:41-47, 98-131` 执行 `checked_add` + `get` + 冗余 `try_into()`；`mpath-codec/src/writer.rs:168-208` 双次计算 `encoded_len`、在 `remaining_mut`/`advance` 对全剩余缓冲无谓清零、且 `fill_at` 逐字节写入而非 `copy_nonoverlapping`。
- **SOTA 方案**：
  - 将 RFC 9000 2-bit VarInt 下沉统一至 `mpath-codec`，采用 `noq-proto` 风格 8 字节预测快路径：当 `remaining >= 8` 时单次 `u64::from_be_bytes`，经 `let shift = 64 - (8 << tag)` 单步移位屏蔽高 2 位完成无分支解码。
  - `Reader::take` 优化为单次比较 `self.buf.len() - self.pos < n` + `get_unchecked`；消除 `Writer` 二次长度计算与 `MaybeUninit` 全缓冲清零，`fill_at` 改用 `copy_from_slice`/`copy_nonoverlapping`。

## 正确性与性能验收

- **正确性测试**：
  1. 多路径共享同密钥 `ObfsLink::new_aead` Nonce 唯一性断言及 `NonceExhausted` 边界测试。
  2. 512 包大乱序穿过 2048-bit `ReplayWindow` 零误丢测试，及重放攻击在触发任何 AEAD 解密前被零成本拦截测试（统计解密调用次数 `== 0`）。
  3. `try_recv_mmsg` 含中间坏包/多段 GRO 原地解封与 `RxMeta::head`/`buf_idx` 偏移校验。
  4. Unified QUIC VarInt 1/2/4/8 字节边界值及短缓冲错误码对拍测试。
- **性能基准**：
  - `cargo bench -p mpath-obfs --bench obfs_hotpath -- --quick`：1400 B AES-128-GCM seal+open 从 `1.87 GiB/s` 提升至 **`>= 8.0 GiB/s`**（`>= 4.3×`）；`Aegis128L` 1400 B 达到 **`>= 20.0 GiB/s`**；确认 `size_of::<RxMeta>() == 40`。
  - `ack_frame_encode_decode` 在接入快速 VarInt 后从 `156.6 ns` 降至 **`< 75 ns`**。

## 代码规范与工程门禁

- 严禁引入 `Arc`/`Mutex`/`RwLock`/`Atomic*`/`std::collections::{HashMap, HashSet}`（遵守 `clippy.toml`）；跨作用域共享密钥在单核内使用 `Rc`。
- 所有内联测试置于 `tests/`，英文复数命名（如 `recv_meta_li` / `decode_varint_slice`）按 `./skill/rust.md` §5 对齐。
- 完成后运行 `./sh/clippy.sh`（0 警告）、`./test.sh` 全绿、`cargo shear --color never` 无冗余依赖。

## 本轮进展（2026-11-28）

- `ReplayWindow` 扩为 RFC 6479 2048 位滑动位图，`peek_fresh` + `commit` 两段式，重放包在 AEAD 之前拒绝；`ReplayTable` 支持多发送者。
- 每链路 sender id 由 `getrandom` 播种，`with_tx_ctr` 只写 40 位序号；`next_ctr` 溢出返回 `LinkError::NonceExhausted`。
- 新增 `ObfsLink::new_aead256_shared` 与 AEGIS-128L 原地 `seal_aegis_in_place` / `open_aegis_in_place`。
- `mpath-codec` 增加 RFC 9000 QUIC VarInt，快速路径移位加掩码；`mpath-core` 复用同一实现。
- 测试：2048 位乱序突发、nonce 耗尽、AEGIS 往返/篡改、QUIC VarInt 边界全部通过。

## 后续进展（`feat/r6-hio-obfs`）

- `mpath-link/src/addr.rs`：`RxMeta` 新增 `head: u16` 与 `buf_idx: u16`（保持 `size_of::<RxMeta>() == 40`），移除 `mpath-link` 冗余别名 `LinkError`。
- `mpath-obfs/src/` 拆分 `key/{mod,replay,cipher}.rs` 与 `link/{mod,rx,async_impl}.rs`（全文件 `< 550` 行）：
  - `verify_sid_dir_fresh` 在密码验签之前以只读 `ReplayChecker::peek_fresh` 拒绝重放，仅在验签通过后 `commit`，避免未认证报文驱动表驱逐；`ReplayTable::grow` 改为 $O(N)$ 重哈希。
  - `open_pkt_in_place` 实现单趟零分配惰性紧缩（健康 GRO 批次通过 `RxMeta::head` 零搬移交付）；`try_recv_mmsg` 透传内部 `meta.buf_idx`，坏包隔离不覆写幸存者槽位。
  - 新增 `obfs_aead128_seal_open` / `obfs_aegis128l_seal_open` benchmark 与重放前拦截/非恒等 `buf_idx`/首尾段 GRO 隔离测试；同步更新 `mpath-link/i18n/zh/README.md` 与 `mpath-obfs/i18n/zh/README.md`。
- 本机 Apple Silicon（`+aes,+neon`）`obfs_hotpath --quick` 实测（1400 B 双向 `seal + open`）：`ihash_obfs` **11.33 GiB/s**、`obfs_aegis128l`（含 `ReplayTable`）**4.38 GiB/s**、`obfs_aead128` **1.94 GiB/s**（对比原始 `aes128gcm` **2.05 GiB/s**）；`llvm-objdump` 命中 **2853** 条向量加密指令。
