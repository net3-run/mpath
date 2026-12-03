# Fjölheimild DoH endingargreining

`mpath-doh` er byggt á [hio](https://atomgit.com/net3/hio) einþræðum fullkominu ósamræmi-kerfi til að framkvæma RFC 8484 DoH-útgjald. Við ræsingu eru innbyggðar forupplýstar IP-tölur fyrir tölunarhlaðvarpa, bæði innlenda (Alibaba, Tencent, 360) og alþjóðlega (Cloudflare, Google, Quad9), sem gera samfyllandi keppniútgjöld mögulegt án opins DNS.

Innanorðs er sjálfstillandi svigrúmsskyllufesting, TTL-mörkuð geymsla og fossmunursíu notuð til að tryggja raunhæfi og minnka biðtíma, án `Arc`, lása eða atómaaferða á heildarleiðinni.

## Notkun og mót

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Smíðað fjölheimilis keppniútgjald, innbyggðar stöðugar IP-tölur fyrir innlenda og alþjóðlega DoH-hnuta
    let resolver = DohResolver::new(DohCfg::default());
    // Samfyllandi útgjöld af AAAA- og A-skrám, sjálfvirkt síað gegn fossmunur og ó-almennum netvettvangi
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Smíðun útgjalds

`DohResolver::new` smíðar þráðbundna útgjald eftir `DohCfg`. Hver upphafið er bundið við eigin forupplýsta IP-hvítlista, innlendir hnútar færa forgöng sjálfstætt, og eru flokkaðir eftir mörgum veitum.

### Útgjaldaferðir

`resolve_a`, `resolve_aaaa`, `resolve_txt` og `resolve_dual` keppa allar með samfyllandi svigrúmsskyllufesting. Við `NxDomain` varðveitt er áreiðandi neikvæð svarmerking; `resolve_dual` sendir AAAA- og A-fyrirspurnir samtímis, minnkar fyrsta pakka seintíma fyrir tvöfaldra stilli.

### Svarsíu

`is_sane_dns_ip` skráð hvort svar-IP fellur innan alþjóðlegs rafræns netvettvangs, kveikja óhagnýta vettvang, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo og algengar DNS-fossmunurhola IP-tölur.
