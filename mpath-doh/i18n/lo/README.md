# ທຸງ DoH ຫຼາຍແຫຼ່ງແບບ recursive

`mpath-doh` ຕັ້ງຢູ່ເທິງ [hio](https://atomgit.com/net3/hio) ລະບົບ runtime ເອັດຊິໂນມິກແບບ single-core ເພື່ອສ້າງ parser DoH ຕາມ RFC 8484. ເມື່ອເປີດ ຈະມີ IP bootstrap ຂອງນອດຈອກປ້ອນແປ້ນພາຍໃນປະເທດ (Alibaba, Tencent, 360) ແລະ ວາງແດນ (Cloudflare, Google, Quad9) ແຖມຢູ່ແລ້ວ ໂດຍບໍ່ຕ້ອງໃຊ້ DNS ເປີດ ກໍ່ສາມາດທຸງແບບ concurrency racing ໄດ້.

ພາຍໃນໃຊ້ການແຈກຢືມ adaptive hedging, cache ທີ່ມີ TTL limit ແລະ filter ຕອບ poisoning ເພື່ອປັບປຸງ availability ແລະ latency ໂດຍທຸກກາລິງບໍ່ໃຊ້ `Arc`, lock ຫຼື ການດຳເນີນ atomic.

## ການໃຊ້ ແລະ interface

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // ສ້າງ parser ທຸງແຂ່ງຂັນຫຼາຍແຫຼ່ງ, ມີ IP ທາງສະຖາບິດຂອງນອດຈອກ DoH ພາຍໃນປະເທດ ແລະ ວາງແດນແຖມຢູ່ແລ້ວ
    let resolver = DohResolver::new(DohCfg::default());
    // ທຸງບັນທຶກ AAAA ແລະ A ແບບ concurrency, ແລ້ວຕາກຕອບ poisoning ຫຼື ທີ່ບໍ່ແມ່ນ public ທຳອິດຕົນເອງ
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### ສ້າງ parser

`DohResolver::new` ສ້າງ parser ແບບ thread-local ຕາມ `DohCfg`. ທຸກ upstream ເຊື່ອມຕໍ່ whitelist ຂອງ IP bootstrap ແບບແຕກຕ່າງກັນ, ໂດຍ default ນອດຈອກພາຍໃນປະເທດມີ priority ກ່ອນ, ແລະ ແບ່ງກຸ່ມລະຫວ່າງ operator ເຫຼົ່າ.

### ວິທີທຸງ

`resolve_a`, `resolve_aaaa`, `resolve_txt` ແລະ `resolve_dual` ທັງໝົດໃຊ້ concurrency hedging ເພື່ອແຂ່ງຂັນ. ເມື່ອຮອບ `NxDomain` ຈະຄົງ semantics ຂອງ authoritative negative response; `resolve_dual` ສົ່ງ query AAAA ແລະ A ພ້ອມກັນ, ຫຼຸດ latency ຂອງ dual-stack first-packet connection.

### ການຕາກຕອບ

`is_sane_dns_ip` ກວດສອບວ່າທີ່ຢູ່ຕອບຢູ່ໃນ range ຂອງ public address ທີ່ສາມາດ route ໄດ້ທົ່ວໂລກ, ຕາກ private segment, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo ແລະ DNS poisoning blackhole IP ທີ່ພົບໄຫວ.
