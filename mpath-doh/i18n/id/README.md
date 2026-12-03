# Penyelesaian Rekursif DoH Multi-Sumber

`mpath-doh` mengimplementasikan resolver DoH RFC 8484 berdasarkan runtime asinkron single-core berbasis penyelesaian [hio](https://atomgit.com/net3/hio). Saat startup, IP bootstrap node terenkripsi domestik (Alibaba, Tencent, 360) dan internasional (Cloudflare, Google, Quad9) sudah tertanam, sehingga resolusi balapan paralel dapat dilakukan tanpa DNS plaintext.

Sekali pun secara internal menggunakan penjadwalan hedging adaptif, cache berbatas TTL, dan penyaring keracunan untuk menjamin ketersediaan dan latensi; seluruh rangkaian tidak memakai `Arc`, lock, maupun operasi atomik.

## Penggunaan dan Antarmuka

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Konstruksi resolver balapan multi-sumber, dengan IP statis node DoH domestik dan internasional tertanam
    let resolver = DohResolver::new(DohCfg::default());
    // Resolusi paralel record AAAA dan A, serta otomatis menyaring alamat keracunan atau non-publik
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Konstruksi Resolver

`DohResolver::new` membuat resolver thread-local berdasarkan `DohCfg`. Setiap upstream mengikat daftar putih IP bootstrap yang independen; secara default node domestik diprioritaskan dan dikelompokkan per beberapa operator agar tersebar.

### Metode Resolusi

`resolve_a`, `resolve_aaaa`, `resolve_txt`, dan `resolve_dual` semuanya berlomba dengan metode hedging paralel. Saat `NxDomain` terdeteksi, semantik balasan negatif otoritatif dipertahankan; `resolve_dual` mengirim kueri AAAA dan A secara bersamaan untuk mengurangi latensi pembentukan koneksi paket pertama pada dual-stack.

### Penyaringan Balasan

`is_sane_dns_ip` memvalidasi apakah alamat balasan termasuk dalam rentang publik yang dapat dirutekan secara global, memblokir segmen privat, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo, serta IP black hole racun DNS yang umum.
