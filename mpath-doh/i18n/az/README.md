# Çoxmənbəli DoH rekursiv həll

`mpath-doh` [hio](https://atomgit.com/net3/hio) tək-çehər tamamlaşma əsaslı asinxron işçisi üzərində RFC 8484 DoH həll edicisini reallaşdırır. İdarəetmə zamanı daxili (Alibaba, Tencent, 360) və beynəlxalq (Cloudflare, Google, Quad9) şifrələnmiş düyünlərin bootstrap IP-ləri əvvəlcədən daxildir, şifrsiz DNS istifadəsi olmadan paralel yarışma həllini təmin edir.

Daxili adaptiv hedc tənzimləməsi, TTL məhdud keş və zəhərləmə filtri istifadə olunaqlığı və gecikməni təmin edir; bütün zəncirdə `Arc`, qıfllar və atomik əməliyyatlardan istifadə edilmir.

## İstifadə və interfeys

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Çoxmənbəli yarışma həll edicisi qurur, daxili və beynəlxalq DoH düyünlərinin statik IP-ləri daxildir
    let resolver = DohResolver::new(DohCfg::default());
    // AAAA və A qeydlərini paralel həll edir, zəhərləmə və ya ictimai olmayan ünvanları avtomatik filtrləyir
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Həll edicinin qurulması

`DohResolver::new` `DohCfg` əsasən thread-lokal həll edicisi yaradır. Hər yuxarı mənbə müstəqil bootstrap IP ağıllı siyahısına bağlanır; defoltda daxili düyünlərə üstünlük verilir və çoxlu operator qruplarına görə paylanır.

### Həll metodları

`resolve_a`, `resolve_aaaa`, `resolve_txt` və `resolve_dual` hamısı paralel hedc üsulu ilə yarışır. `NxDomain` uyğunsuzluğu zamanı rəsmi mənfi cavab semantikası qorunur; `resolve_dual` eyni anda AAAA və A sorğularını göndərərək dual-stack ilk paket bağlantı gecikməsini azaldır.

### Cavab filtri

`is_sane_dns_ip` cavab ünvanının qlobal marşrutlaşdırıla bilən ictimai intervala aid olub-olmadığını yoxlayır; xüsusi şəbəkə segmentlərini, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo və adi DNS zəhərləmə qara dəlik IP-lərini bloklayır.
