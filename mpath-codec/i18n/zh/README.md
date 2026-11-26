# 轻量二进制编解码

`mpath-codec` 提供面向传输协议零拷贝解析的手写大端序与无冗余 LEB128 varint 编解码原语，支持 `Writer::rewind` 回滚已写区域，并通过 `encode_to_vec` 与 `encode_u32_framed` 一次成型独立缓冲，仅依赖 `thiserror`。

## 接口与用法

```rust
use mpath_codec::{Decode, Encode, Reader, Writer};

let mut buf = [0u8; 32];
let mut w = Writer::new(&mut buf);
w.varint(42).unwrap();
"mpath".encode(&mut w).unwrap();

let wire = w.finish();
let mut r = Reader::new(wire);
assert_eq!(r.varint().unwrap(), 42);
assert_eq!(<&str>::decode(&mut r).unwrap(), "mpath");
```
