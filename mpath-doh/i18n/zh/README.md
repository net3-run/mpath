# 多源极速递归解析库

`mpath-doh` 基于 [qio](https://atomgit.com/io3/qio) 单核完成式异步运行时实现 RFC 8484 DoH 解析器，启动即内置国内（阿里、腾讯、360）与国际（Cloudflare、Google、Quad9）加密节点的引导 IP，无需明文 DNS 即可并发竞速解析。

内部以自适应对冲调度、TTL 有界缓存和投毒过滤保障高可用与低延迟，全链路零 `Arc`、零锁、零原子操作。

## 使用与接口

```rust
use aok::{OK, Void};
use mpath_doh::{DohCfg, DohResolver};
use qio::Runtime;

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // 构造多源竞速解析器，内置国内与国际 DoH 节点静态 IP
    let resolver = DohResolver::new(DohCfg::default());
    // 并发解析 AAAA 与 A 记录并自动过滤投毒或非公网地址
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### `DohResolver::new`

根据 `DohCfg` 创建线程局部多源 DoH 解析器。每个上游绑定独立 bootstrap IP 白名单，默认开启国内节点优先与多运营商分组打散。

### `resolve_a` / `resolve_aaaa` / `resolve_txt` / `resolve_dual`

执行并发对冲竞速解析，命中 `NxDomain` 时立即保留权威否定应答语义；`resolve_dual` 同时发射 AAAA 与 A 查询以降低双栈首包建联时延。

### `is_sane_dns_ip`

校验应答地址是否属于全球可路由公网区间，拦截私有网段、CGNAT（`100.64.0.0/10`）、Fake-IP、Teredo 以及国内常见 DNS 投毒黑洞 IP。
