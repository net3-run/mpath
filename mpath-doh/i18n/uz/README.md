# Koʻp manbalikli DoH rekursiv tahlili

`mpath-doh` [hio](https://atomgit.com/net3/hio) bir yadroli toʻliqlik asosidagi asinxron runtimeʼga asoslanib RFC 8484 DoH tahlilchisini amalga oshiradi. Ishga tushganda ichki (Ali, Tencent, 360) va xalqaro (Cloudflare, Google, Quad9) shifrlangan tarmoq tugunlarining bootstrap IP manzillari oldindan joylashtirilgan, shuning uchun ochiq matnli DNSʼsiz bir vaqtda raqobatli tahlil amalga oshiriladi.

Ichki tuzilishda moslashuvchan hedging jadvali, TTL chegarali kesh va zeharlash filtri orqali ishonchlilik va kechikish taʼminlanadi; butun zanjirda `Arc`, qulflar yoki atom operatsiyalardan foydalanilmaydi.

## Ishlatish va interfeys

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Koʻp manbalikli raqobat tahlilchisini yaratadi; ichki va xalqaro DoH tugunlarining statik IP manzillari oldindan joylashtirilgan
    let resolver = DohResolver::new(DohCfg::default());
    // AAAA va A yozuvlarni bir vaqtda tahlil qiladi, zeharlangan yoki umumiyla maromaton qilinadigan boʻlmagan manzillarni avtomatik ravishda chiqarib tashlaydi
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Tahlilchini yaratish

`DohResolver::new` `DohCfg` asosida thread-lokal tahlilchini yaratadi. Har bir upstream oʻziga xos bootstrap IP oq roʻyxatiga bogʻlangan; standart sozlamada ichki tarmoq tugunlari ustuvor boʻlib, koʻp operatorlar boʻyicha guruhlanib tarqatiladi.

### Tahlil usullari

`resolve_a`, `resolve_aaaa`, `resolve_txt` va `resolve_dual` barchasi bir vaqtda hedging usulida raqobat qiladi. `NxDomain` uchraganda avtorlik manfiy javob semantikasi saqlanadi; `resolve_dual` AAAA va A soʻrovlarini bir vaqtda yuborib, ikki stakli dastlabki paket ulanish kechikishini kamaytiradi.

### Javob filtri

`is_sane_dns_ip` javob manzilining global maromaton qilinadigan ochiq tarmoq intervaliga tegishli yoki yoʻqligini tekshiradi; xususiy tarmoq bloklarini, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo hamda keng tarqalgan DNS zeharlash "qora tuynuk" IP manzillarini bloklaydi.
