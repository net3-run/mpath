# Penyelesaian Rekurif DoH Berbilang Sumber

`mpath-doh` dibina berasaskan runtime asinkron single-core berasaskan penyiapan [hio](https://atomgit.com/net3/hio) yang implementi penterjemah DoH RFC 8484. Pada permulaan, IP bootstrap nod terenkripsi domestik (Ali, Tencent, 360) dan antarabangsa (Cloudflare, Google, Quad9) sudah terbina, membolehkan penyelesaian pacu serentak tanpa DNS teks biasa.

Secara dalaman, penjadualan lindung adaptif, cache terhad TTL dan penapisan pencucuhan mengesahkan kebolehgunaan dan kelewatan; keseluruhan rantaian tidak menggunakan `Arc`, kunci, atau operasi atom.

## Penggunaan dan Antaramuka

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Bina penterjemah pacu berbilang sumber, dengan IP statik nod DoH domestik dan antarabangsa terbina
    let resolver = DohResolver::new(DohCfg::default());
    // Penyelesaian rekod AAAA dan A secara serentak, serta penapisan automatik alamat pencucuhan atau bukan awam
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Pembinaan Penterjemah

`DohResolver::new` menghasilkan penterjemah tempatan hura mengikut `DohCfg`. Setiap hulu terikat kepada senarai putih IP bootstrap yang bebas, dengan nod domestik diberi keutamaan secara lalai, dan disebar mengikut kumpulan multi-pemborong.

### Kaedah Penyelesaian

`resolve_a`, `resolve_aaaa`, `resolve_txt` dan `resolve_dual` semuanya berpacu dengan kaedah lindung serentak. Apabila `NxDomain` dicapai, makna tindak balas penafian berkuasa dikekalkan; `resolve_dual` menghantar pertanyaan AAAA dan A serentak, mengurangkan kelewatan pembinaan pautan pakej pertama dwi-stak.

### Penapisan Tindak Balas

`is_sane_dns_ip` mengesahkan sama ada alamat tindak balas berada dalam julat awam global yang boleh diuterkan, menyekat segmen persendirian, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo, dan IP liang hitam pencucuhan DNS yang biasa.
