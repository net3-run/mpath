[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 轻量二进制编解码

`mpath-codec` 为传输协议提供手写的大端序编解码原语：定长整数、规范 LEB128 变长整数、RFC 9000 QUIC 两比特前缀变长整数，以及可零拷贝切片的 `Reader`。

通过 `Encode` / `Decode` 特征接入自定义类型，不依赖序列化框架，也不分配中间缓冲。

- [使用与接口](#使用与接口)
  - [`Encode` 与 `Decode`](#encode-与-decode)
  - [`Writer` 与 `Reader`](#writer-与-reader)
  - [变长整数](#变长整数)
  - [辅助函数](#辅助函数)

## 使用与接口

```rust
//! 演示 Writer/Reader 往返编解码与 QUIC 变长整数。

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // 写入规范 LEB128 变长整数与字符串
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // 从同一缓冲区零拷贝读回
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC 两比特前缀变长整数
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` 与 `Decode`

`Encode::encode(&self, w: &mut Writer)` 写入调用方缓冲；`Decode::decode(&mut Reader)` 从切片读取。

已为定长整数、`bool`、`&str` / `String`、`&[u8]` / `Vec<u8>`、`[u8; N]`、`Option<T>` 与二元组实现。字节串和字符串前置 LEB128 长度；`Option` 以 `0` / `1` 标记；整数一律大端序。

`decode_exact` 解码整段切片并拒绝尾随字节。启用 `bytes` 特性后额外支持 `Bytes`。

### `Writer` 与 `Reader`

`Writer::new(&mut [u8])` 从固定缓冲写入，越界返回 `BufferFull`；`position` / `rewind` 用于回填或重写，`fill_u32_be` 可在预留位置补写长度。`finish` 返回已写入的切片。

`Reader::new(&[u8])` 零拷贝读取。`take(n)` 返回借用切片，`take_rest` 取剩余部分，`array::<N>()` 复制定长数组，`skip` 前进。`position` / `remaining` / `is_empty` 用于边界判断。

### 变长整数

`varint::encoded_len` 计算 LEB128 字节数；`Writer::varint` 与 `Reader::varint` 写读，解码拒绝非最短编码。

`varint::encode_quic` / `decode_quic` 处理 RFC 9000 的两比特长度前缀格式，`quic_len` 返回所需字节数（1、2、4 或 8），`QUIC_MAX` 为最大值。

### 辅助函数

- `encode_vec` / `decode_vec`：无数量上限的带前缀向量编解码；解码容量受剩余字节约束。
- `encode_slice` / `decode_vec_bounded`：需要显式上限的场景，解码同时受 `max_len` 与剩余字节约束。
- `encode_to_vec`：写入新分配缓冲，遇到 `BufferFull` 自动倍增。
- `encode_u32_framed`：一次写成 `[u32_be 长度 | 负载]`。
- `encode_vec_uninit`：直接在未初始化容量上写入，避免清零。

