[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 基于 `ihash` 的数据包混淆与解复用

`mpath-obfs` 为多路径传输提供轻量级流混淆、标签完整性校验以及共享端口 `O(1)` 会话路由，配合 [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) 可直接包装任意零拷贝异步链路。

协议提供两种固定包头：`ihash` 流混淆模式为 20 字节（`wire_sid(8) | nonce(8) | tag(4)`），AEAD 模式（`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`）为 32 字节（额外携带 16 字节认证标签），均支持共享固定端口下的 `O(1)` 会话解复用。

- [性能对比](#性能对比)
- [使用与接口](#使用与接口)
  - [`ObfsKey` 与帧格式](#obfskey-与帧格式)
  - [`ObfsLink` 链路包装器](#obfslink-链路包装器)
- [性能评测明细](#性能评测明细)
  - [64 字节](#64-字节)
  - [512 字节](#512-字节)
  - [1400 字节](#1400-字节)
  - [评测方法](#评测方法)
  - [复现](#复现)

## 性能对比

单机 Criterion 微基准（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。同一缓冲上的 seal+open 往返：

![mpath-obfs 各算法随报文长度的吞吐](https://x-0.kdns.fr/toIMjfC8eQyrdEw9IETTUrpUdtRg9T7GvhvwsTf7MTU)

表内单位 `MiB/s`，越大越好：

| 算法              |   64 B |  512 B |  1400 B |
| ----------------- | -----: | -----: | ------: |
| ihash obfs        | 3487.5 | 9627.7 | 11735.4 |
| AES-128-GCM       | 1028.7 | 2124.0 |  2117.4 |
| obfs + AEAD-128   |  934.1 | 1997.9 |  2041.6 |
| obfs + AEGIS-128L |  525.3 | 2853.8 |  4488.5 |


## 使用与接口

```rust
//! 演示 `ObfsKey` 原地封包、`O(1)` 会话识别与原地解包。

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // 原地混淆明文并在前 20 字节写入混淆头与校验标签
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // 共享端口复用器无需持有完整会话状态即可 O(1) 提取会话标识
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // 校验标签并原地还原明文切片
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

完整代码见 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs)。

### `ObfsKey` 与帧格式

- `ObfsKey::from_uuid(uuid)`：从 16 字节会话 UUID 派生会话路由 ID、标签种子与随机数盐。
- `ObfsKey::peek_session_id(pkt)`：不解密负载即从 20 字节包头恢复 `session_id()`。
- `seal_in_place` / `seal_into`：`ihash` 模式下生成方向区分 nonce、异或密钥流与 32 位标签；`ObfsMode` 开启 AEAD 时另提供 `seal_aead_in_place`、`seal_aead256_in_place` 与 `seal_aegis_in_place`。
- `open_in_place` / `open_shift`：校验会话 ID 与 32 位标签并原地脱混淆。
- `open_in_place_table`：在上述校验上增加方向位与多发送者重放表，适合服务端为同一会话的漫游路径复用一张表。

### `ObfsLink` 链路包装器

实现 [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) 的 `AsyncLink<B>` 特征：

- 收发过程在调用方归还的 `OwnedBuf` 内完成原地处理与校验，不额外分配堆缓冲。
- `recv_meta_bytes` 直接在 `BytesMut` 上原地解包，GRO 分段共享同一块接收内存；`try_recv_mmsg` 原地验证后通过 `RxMeta::head` 与 `buf_idx` 零搬移交付。
- 通过 `new_aead`、`new_aead256`、`new_aead256_shared` 与 `new_aegis` 可启用 AES-128-GCM、共享轮密钥的方向性 AES-256-GCM 或 AEGIS-128L，并对应提供 `open_aead_in_place`、`open_aead256_in_place` 与 `open_aegis_in_place`。
- 所有构造器默认启用方向校验与 2048 位滑动重放窗口；重放表从 8 个 sender 起按需增长，覆盖服务端的多路径与打洞探测扇出。仅在上层已做同等校验时才用 `without_replay_guard` 关闭。
- 所有构造器都会通过 `getrandom` 为每条链路分配独立的 23 位发送者 ID，使同一会话的兄弟路径不复用 nonce；`with_tx_ctr` 仅覆写低 40 位包序号，耗尽时返回 `mpath_link::Error::NonceExhausted`。
- 透传底层链路的 `send_many` 与 Linux GSO 批量发送能力。

## 性能评测明细

评测时间：2026-12-01；Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### 64 字节

表内延迟单位 `ns`，吞吐单位 `MiB/s`。

| 算法              |  延迟 |   吞吐 |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 字节

表内延迟单位 `ns`，吞吐单位 `MiB/s`。

| 算法              |  延迟 |   吞吐 |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 字节

表内延迟单位 `ns`，吞吐单位 `MiB/s`。

| 算法              |  延迟 |    吞吐 |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### 评测方法

每次迭代在同一块缓冲上原地 seal 再 open，校验明文长度。`ihash obfs` 只做混淆与完整性校验；`AES-128-GCM` 使用 `aes-gcm` 独立实现；`obfs + AEAD-128` 与 `obfs + AEGIS-128L` 组合混淆头与对应 AEAD。AEGIS 的重放表在样本间复用，计数器每轮递增。

### 复现

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```


