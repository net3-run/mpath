# 002 操作系统随机固定端口池与 UDP/TCP 解耦并发

状态：Done（提交 `12a7a93`）

## 完成内容

- `mpath-core` (`MpSession::plan_peer_port_expansion`)：先按 `(link_idx, remote)` 去重再按 `avail` 截断，确保 `path_max == port_cnt` 时不丢弃非连续随机端口。
- `mpath-hio` (`HioUdpLink::bind_pool` / `bind_addr_li`、`HioMpListener::plan_addr_li`)：`:0` 绑定时用 `ihash::HashSet` 去重操作系统分配的随机端口并保持原绑定集跨会话复用。
- `msync` (`run_serve_notify`、`resolve_peer_addr_li`、`bootstrap`)：
  - `serve --listen IP:0` 首次绑定随机端口后跨会话与空闲超时保持端口不变；
  - 客户端支持单入口 `host:port`（1-RTT 自动发现全部随机端口）与显式 `host:p1,p2,...`（去重并校验非零端口）；
  - 解耦 UDP（`--ports`，默认 `4`，范围 `1..=8`）与 TCP（`--tcp-conns`，默认 `3`，范围 `1..=6`）并发度，`tcp_only` 跳过多余 UDP 绑定并基于单随机 TCP 端口并发 1-RTT 建联，服务端以 `AbortOnDrop` + 状态机实现并发认证与快速失败。
- `clippy.sh` 零警告、`./test.sh` 全量 `184/184` 通过，中文文档已同步。
