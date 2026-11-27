# 多路径并发可靠传输协议

提供独立可引入的多源多路径可靠传输协议 `mpath-core`，基于纯状态机核心，可在同一会话内为不同数据流同时分配控制、高速或低优先级不卡拥塞通道。

支持每路径独立包号空间、64 位跨路径选择性负确认 `SNACK`、三阶段 `ACK_FREQUENCY` 降频确认、零运算尾包跨路径克隆、多端口对角调度与 `Probe` 指数退避探测重启。

异构路径按最早完成优先（ECF）调度；有序流再叠加 BLEST 队头阻塞判断，慢路径落后于最快健康路径一个 RTT 窗口以上时，只有排在它后面的字节仍在接收端重排预算内才继续发送，避免 1200 字节隧道或高 RTT 公网线路卡住整条有序流。

零异步运行时依赖：`FlightRing` 定长环以 O(1) 维护在途包，4096 位滑动位图 `RecvBitmap` 与 `VecDeque` 溢出队列记录乱序到达，已完成流自动回收并拦截迟到重复帧；事务式包回滚在解析失败时不留残状态，接收侧经 `on_datagram_bytes` 从 `Bytes` 直接切片负载，发送侧经 `TxSink` / `poll_transmit_into` 原地写入调用方缓冲池。

> 性能实测（2026-11-26 Criterion 微基准）：`wire/data_header_encode_decode` 60.6 ns（19.97 GiB/s），`reassemble/reassemble_1mib_block_ooo`（1 MiB 四路交错乱序重组）127.3 µs（7.67 GiB/s），`session_4path_loss/tx_rx_4path_5pct_loss_sack`（4 路径 5% 丢包 SACK 恢复）889.2 µs（1.36 GiB/s）；`alloc.rs` 验证稳定态收发与 ACK/SACK **0 次堆分配**。

队头阻塞预算、队列时延与 pacing 唤醒全部复用 `mpath_cc::mul_div`，热路径不出现软件 128 位除法。

## 使用与接口

```rust
//! 演示在内存回环队列上建立两个无运行时 `MpSession` 对端并经不同拥塞通道收发数据。

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps, LinkKind};

fn loopback_addr(port: u16) -> LinkAddr {
  let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
  addr.ip[12..16].copy_from_slice(&[127, 0, 0, 1]);
  addr.port_hint = port;
  addr
}

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = loopback_addr(40001);
  let srv_addr = loopback_addr(40002);

  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

纯状态机协议核心：负责连接握手、独立路径包号空间、跨路径 `SNACK` 负确认重注入与双路延迟隔离、三阶段自适应确认频率、高损路径尾包克隆、双拥塞通道配额、按需原地热切单流优先级（`set_stream_class`）或全局拥塞模式（`set_congestion_mode`）及无序号 MTU 探测。

`add_path_with_meta(link, remote, caps, mtu_hint, now)` 按地址族选择初始包预算与探测上限：IPv4 默认以 `1340` 字节起步、上限 `1472`，IPv6 以 `1200` 字节起步、上限 `1452`，配置巨帧提示时上限可达 `8972`，声明 `RELIABLE_STREAM` 的路径保持 `mtu_hint` 不降夹；当底层套接字不支持不分片（标记 `LinkCaps::MAY_FRAGMENT`）时跳过向上探测，支持时则通过 `on_path_emsgsize` 零 RTT 缩窄上界，并沿 `[1452, 1380, 1280]` 台地、16 字节早停步长与 RTT 自适应超时完成二分上探。混合流黑洞检测仅在小包（`<= 1200`）正常确认且大包连续丢失 3 次以上，或 2 秒内无数据交付时才判定黑洞并降回 `1200`，随后按 `3s / 8s / 15s / 30s` 阶梯退避重探，并在重注入时零拷贝拆包避免阻塞重传队列；`add_path_with_caps` 保持原有行为。

### `mpath-qio`

异步零拷贝驱动实现位于 [mpath-qio](https://atomgit.com/net3/mpath/tree/main/mpath-qio)，通过 [qio](https://atomgit.com/net3/qio) 单核心异步运行时、`qio::chan` 有界通道、定长 `SlabPage` 对象池与批收发 / `UDP_SEGMENT` GSO 批量发包对接绑核工作线程。
