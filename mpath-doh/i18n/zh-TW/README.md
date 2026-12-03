# 多來源 DoH 遞迴解析

`mpath-doh` 基於 [hio](https://atomgit.com/net3/hio) 單核完成式非同步執行時實現 RFC 8484 DoH 解析器。啟動即內建國內（阿里、騰訊、360）與國際（Cloudflare、Google、Quad9）加密節點的引導 IP，無需明文 DNS 即可並發競速解析。

內部使用自適應對沖排程、TTL 有界快取與投毒過濾，保障可用性與延遲，全鏈路不使用 `Arc`、鎖或原子操作。

## 使用與介面

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // 建構多來源競速解析器，內建國內與國際 DoH 節點靜態 IP
    let resolver = DohResolver::new(DohCfg::default());
    // 並發解析 AAAA 與 A 記錄，並自動過濾投毒或非公網位址
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### 建構解析器

`DohResolver::new` 根據 `DohCfg` 建立執行緒局部解析器。每個上游綁定獨立的 bootstrap IP 白名單，預設國內節點優先，並依多服務供應商分組打散。

### 解析方法

`resolve_a`、`resolve_aaaa`、`resolve_txt` 與 `resolve_dual` 皆以並發對沖方式競速。命中 `NxDomain` 時保留權威否定應答語義；`resolve_dual` 同時發出 AAAA 與 A 查詢，降低雙棧首封封包建立連線延遲。

### 應答過濾

`is_sane_dns_ip` 校驗應答位址是否屬於全球可路由公網區間，攔截私有網段、CGNAT（`100.64.0.0/10`）、Fake-IP、Teredo 以及常見的 DNS 投毒黑洞 IP。
