[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# NAT 行为分类与 STUN 编解码

`mpath-nat` 是无 I/O 的 NAT 判定库：把 STUN 探测得到的映射地址整理成 9 种 NAT 行为，并根据端口偏移判断对称 NAT 是否可预测、能否直接打洞。

同一 crate 还提供 RFC 5389 STUN 绑定报文编解码、NAT-PMP 与 PCP 端口映射报文解析，以及给并发探测复用的 EWMA 与对冲延迟计算。

- [使用与接口](#使用与接口)
  - [`NatType`](#nattype)
  - [`NatClassifier`](#natclassifier)
  - [STUN 报文](#stun-报文)
  - [端口映射](#端口映射)
  - [延迟估计](#延迟估计)
  - [相关 crate](#相关-crate)

## 使用与接口

```rust
//! 演示 STUN 绑定报文的编解码与 NAT 行为分类。

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // 编码请求并回读，验证 FINGERPRINT 与字段一致
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // 构造携带映射地址的响应并解码
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // 用观测结果判定 NAT 行为：映射不变且未收到换 IP/端口的响应
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

完整代码见 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)。

### `NatType`

9 个取值的枚举，对齐 RFC 5780 与可预测步长的对称 NAT：

- `OpenInternet`：本机公网地址与映射地址一致。
- `NoPat`：公网 IP，但端口被 1:1 改写。
- `FullCone`、`Restricted`、`PortRestricted`：端点无关映射的锥形 NAT，区别在入站过滤条件。
- `Symmetric`：映射端口随目的地址变化，偏移不可预测。
- `SymUdpFirewall`：只放行已有出站记录的目的，映射本身不随目的变化。
- `SymmetricEasyInc`、`SymmetricEasyDec`：端口按固定正/负步长递增，可预测并用于端口喷洒。

判定辅助：`is_open`、`is_cone`、`is_easy_sym`、`is_symmetric`。序列化用 `as_u8` / `from_u8`，实现 `Encode` / `Decode`。

### `NatClassifier`

`NatProbeInput` 接收一次探测的全部原始观测：

- `local_addr`：本地绑定地址。
- `mapped_primary`：主 STUN 端点报告的外部地址。
- `mapped_other`：同一本地 socket 请求第二个 STUN 端点得到的映射。
- `mapped_stun_li`：按查询顺序记录的多个独立 STUN 映射。
- `recv_change_ip_port`、`recv_change_port`：RFC 5780 换 IP/换端口回包是否到达。
- `port_sample_li`：多次顺序绑定得到的映射端口，用于推断步长。

`NatClassifier::classify(&input)` 返回 `NatReport { nat, mapped, stride }`。`stride` 为推断出的端口步长，无法推断时为 0。

### STUN 报文

`StunReq` 表示 Binding Request，字段为 12 字节 `tx_id`、`change_ip`、`change_port` 与 `add_fingerprint`。`encode_to(&mut buf)` 写入报文并返回长度，`decode_from(pkt)` 校验 magic cookie 与 FINGERPRINT。`StunResp` 携带 `mapped` 与 `other` 两个可选端点，编解码接口相同。

### 端口映射

- `MapRequest` + `MapProtocol`：`encode_natpmp` 生成 NAT-PMP 请求，`encode_pcp` 生成 PCP 请求。
- `decode_natpmp_map` / `decode_pcp_map`：解析响应，得到 `MapLease` 或 `PcpMapResponse`。
- `renew_after_sec`：按租期给出续约时间。

### 延迟估计

`EwmaRtt` 用 `record_ok(rtt_us)` 折叠成功样本（alpha 为 1/4），`record_fail(now_ns)` 指数退避进入冷却，`in_cooldown` 查询是否仍在冷却。

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` 取 RTT 的 p75 乘 1.5，夹在给定区间内，用作并发请求的对冲延迟；无样本时返回 `fallback`。

### 相关 crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)：二进制读写与 `Encode` / `Decode`。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：使用分类结果选择打洞策略。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：模拟 9 状态 NAT 网关。

