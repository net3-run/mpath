# Kelių šaltinių DoH rekursinis sprendimas

`mpath-doh` – tai RFC 8484 DoH sprendiklis, sukurtas naudojant [hio](https://atomgit.com/net3/hio) vieno branduolio, užbaigimu grįstą asinchroninę vykdymo aplinką. Paleidimo metu jame jau yra įmontuoti Kinijos (Alibaba, Tencent, 360) ir tarptautinių (Cloudflare, Google, Quad9) šifruotų mazgų pradinės įkrovos IP adresai, todėl vardus galima spręsti lygiagrečiomis lenktynėmis nenaudojant nešifruoto DNS.

Viduje pasiekiamumą ir mažą delsą užtikrina adaptyvusis atsarginių užklausų planavimas, TTL apribota talpykla ir užterštų atsakymų filtravimas; visoje grandinėje nenaudojami `Arc`, užraktai ar atominės operacijos.

## Naudojimas ir sąsajos

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Kuriamas kelių šaltinių lenktyniaujantis sprendiklis su įmontuotais statiniais Kinijos ir tarptautinių DoH mazgų IP adresais
    let resolver = DohResolver::new(DohCfg::default());
    // Lygiagrečiai sprendžia AAAA ir A įrašus bei automatiškai išfiltruoja užterštus arba ne viešojo interneto adresus
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Sprendiklio kūrimas

`DohResolver::new` pagal `DohCfg` sukuria gijai lokalų sprendiklį. Kiekvienas aukštesniojo lygio serveris susiejamas su atskiru pradinės įkrovos IP adresų baltuoju sąrašu; pagal numatytuosius nustatymus pirmenybė teikiama Kinijos mazgams, o pagal skirtingus operatorius sugrupuoti mazgai sumaišomi.

### Sprendimo metodai

`resolve_a`, `resolve_aaaa`, `resolve_txt` ir `resolve_dual` lenktyniauja naudodami lygiagretų atsarginių užklausų mechanizmą. Gavus `NxDomain`, išsaugoma autoritetingo neigiamo atsakymo semantika; `resolve_dual` vienu metu siunčia AAAA ir A užklausas, taip sumažindamas dviejų stekų aplinkoje pirmojo paketo siuntimo ir ryšio užmezgimo delsą.

### Atsakymų filtravimas

`is_sane_dns_ip` patikrina, ar atsakyme nurodytas adresas priklauso visuotinai maršrutizuojamų viešųjų adresų diapazonui, ir blokuoja privačių tinklų diapazonus, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo bei įprastus DNS užteršimui naudojamus juodosios skylės IP adresus.
