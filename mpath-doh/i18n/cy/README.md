# Dadansoddiad Recyrcuol DoH Aml-Ffynhonnell

Mae `mpath-doh` yn adeiladu dadansoddwr DoH RFC 8484 ar yr amsered weithredol aflwythol seiliedig ar gorffwning un-silfen [hio](https://atomgit.com/net3/hio). Ar gychwyn, mae IPiau rhychwant nodweddion amgryd weddyddu cartrefol (Alibaba, Tencent, 360) a rhyngwladol (Cloudflare, Google, Quad9) wedi'u meiddio, gan ganiatáu dadansoddiad gwrthrychol cydamserol heb DNS plaen.

Yn fewnglwm, mae amsered gwrthgyferbynnol addadadol, cylefin perthynol TTL a hidlo gwenwyn yn sicrhau hygyrchedd a oediad, heb ddefnyddio `Arc`, cloi na gweithrediadau atomig ar y llwybr cyfan.

## Defnyddio ac Rhyngwyneb

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Adeiladu dadansoddwr gwrthrychol aml-ffynhonnell, gydag IPiau statig nodweddion DoH cartrefol a rhyngwadol wedi'u meiddio
    let resolver = DohResolver::new(DohCfg::default());
    // Dadansoddi recordiau AAAA a A yn gydamserol, a hidlo gwenwyn na chyfeiriadau di-gyhoeddus yn awtomatig
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Adeiladu Dadansoddwr

Mae `DohResolver::new` yn creu dadansoddwr lleol i'r gwefr yn seiliedig ar `DohCfg`. Mae pob amhestryn wedi'i gysylltu â rhestr wen IPiau rhychwant annibynnol, gyda nodweddion cartrefol yn bennaf yn rhagosodedig, a grwpio a gwasgaru drwy aml-fasnachwr.

### Dulliau Dadansoddi

Mae `resolve_a`, `resolve_aaaa`, `resolve_txt` a `resolve_dual` i gyd yn gwrthrychol drwy amsered gwrthgyferbynnol. Ar dderbyn `NxDomain`, caiff ystyr ateb gwrth-ddarlawn awdurdodol ei gadw; mae `resolve_dual` yn anfon holiadau AAAA a A ar yr un pryd, gan leihau oediad cysylltu prif-bacell stack deuol.

### Hidlo Atebion

Mae `is_sane_dns_ip` yn dilysuo a yw cyfeiriad yr ateb o fewn ystod gyhoeddus hygyrchus llwytho amrywdau byd-eang, gan gwahardd parthau preifat, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo ac IPiau du-ddarlwyn gwenwynus DNS cyffredin.
