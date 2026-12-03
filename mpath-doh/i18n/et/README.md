# Mitmeallika DoH rekursiivne lahendamine

`mpath-doh` on rajatud [hio](https://atomgit.com/net3/hio) ühe tuumaga lõpetuspõhisele asünkroonsele ajutusele ning teostab RFC 8484 DoH lahendajat. Käivitamisel on sisse ehitatud kodumaalsete (Alibaba, Tencent, 360) ja rahvusvaheliste (Cloudflare, Google, Quad9) krüpteeritud sõlmede bootstrap-IP-aadressid, mis võimaldavad samaaegse võistluse korral lahendada ilma avatud kujul DNS-i kasutamata.

Siseselt tagab kättesaadavuse ja madala viivitusaeg kohanduv hedgingu juhtimine, TTL-iga piiratud vahemälu ning mürgituse filtreerimine; kogu teekonnal ei kasutata `Arc`i, lukke ega aatomtoiminguid.

## Kasutamine ja liides

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Loob mitmeallika võistluslahendaja, sisemised kodumaalsete ja rahvusvaheliste DoH-sõlmede staatilised IP-aadressid
    let resolver = DohResolver::new(DohCfg::default());
    // Lahendab konkurentsiga AAAA ja A kirjed ning filtreerib automaatselt mürgitatud või mitteametlikud aadressid
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Lahendaja loomine

`DohResolver::new` loob `DohCfg` alusel lõuendilokaalse lahendaja. Iga ülemine sõlm seotakse sõltumatu bootstrap-IP valgenimekirjaga, vaikimisi eeldatakse kodumaalset sõlme ning hajutatakse mitme operaatori rühmituse järgi.

### Lahendusmeetodid

`resolve_a`, `resolve_aaaa`, `resolve_txt` ja `resolve_dual` võistlevad kõik samaaegse hedgingu viisil. `NxDomain` tabamisel säilitatakse volitusliku negatiivse vastuse semantika; `resolve_dual` saadab samaaegselt AAAA ja A päringud, vähendades kaksikpilastrist esimese paketi ühendusviivitust.

### Vastuse filtreerimine

`is_sane_dns_ip` kontrollib, kas vastuse aadress kuulub globaalselt routitavasse avaliku võrgu vahemikku, tõkatab privaatvõrgu segmente, CGNAT-i (`100.64.0.0/10`), Fake-IP-i, Teredo ning levinud DNS-mürgituse mustade aukude IP-aadresse.
