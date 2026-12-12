[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 多源 DoH 递归解析

`mpath-doh` 基于 [hio](https://atomgit.com/net3/hio) 单核完成式异步运行时实现 RFC 8484 DoH 解析器。启动即内置国内（阿里、腾讯、360）与国际（Cloudflare、Google、Quad9）加密节点的引导 IP，无需明文 DNS 即可并发竞速解析。

内部用自适应对冲调度、TTL 有界缓存和投毒过滤保障可用性与延迟，全链路不使用 `Arc`、锁或原子操作。

- [使用与接口](#使用与接口)
  - [构造解析器](#构造解析器)
  - [解析方法](#解析方法)
  - [应答过滤](#应答过滤)

## 使用与接口

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // 构造多源竞速解析器，内置国内与国际 DoH 节点静态 IP
    let resolver = DohResolver::new(DohCfg::default());
    // 并发解析 AAAA 与 A 记录，并自动过滤投毒或非公网地址
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### 构造解析器

`DohResolver::new` 根据 `DohCfg` 创建线程局部解析器。每个上游绑定独立的 bootstrap IP 白名单，默认国内节点优先，并按多运营商分组打散。

### 解析方法

`resolve_a`、`resolve_aaaa`、`resolve_txt` 与 `resolve_dual` 都以并发对冲方式竞速。命中 `NxDomain` 时保留权威否定应答语义；`resolve_dual` 同时发出 AAAA 与 A 查询，降低双栈首包建联时延。

### 应答过滤

`is_sane_dns_ip` 校验应答地址是否属于全球可路由公网区间，拦截私有网段、CGNAT（`100.64.0.0/10`）、Fake-IP、Teredo 以及常见的 DNS 投毒黑洞 IP。

