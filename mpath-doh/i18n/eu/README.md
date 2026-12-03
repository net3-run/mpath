# Iturri anitzeko DoH ebazpen errazkaria

`mpath-doh` [hio](https://atomgit.com/net3/hio) nukleu bakarreko osaketa-oinarrizko asinkro irabazketa-ortuan oinarrituta, RFC 8484 DoH ebazlea inplementatzen du. Abioan, herrialdeko (Ali, Tencent, 360) eta nazioarteko (Cloudflare, Google, Quad9) nodo xifratuen bultzaketa IPak barne ditu, testuinguru zuzeneko DNS barik konpetitibo eta paraleloan ebazten.

Barnean, moldagarri hedging eske-dauka, TTL mugatuko katea eta pozoitze-iragazia erabiltzen ditu egonkortasuna eta atzerapena bermatzeko; osoko bidean ez du `Arc`, blokeorik edo atomiko eraketarik erabiltzen.

## Erabilera eta interfazea

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Iturri anitzeko konpetitibo ebazlea eraikitzen da, herrialdeko eta nazioarteko DoH nodo estatak IPak barne
    let resolver = DohResolver::new(DohCfg::default());
    // AAAA eta A erregistroak paraleloan ebazten dira, eta automatikoki iragazten dira pozoituta edo publiko ez diren helbideak
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Ebazlea eraikitzea

`DohResolver::new` `DohCfg`-ren arabera hileta lokal ebazlea sortzen du. Goiko bide bakoitzak bultzaketa IP zuri zerrenda berezia du; lehenetsita, herrialdeko nodoak lehenetsi ohi dira, eta operadore anitzetako taldetan banatu ohi dira.

### Ebazte metodoak

`resolve_a`, `resolve_aaaa`, `resolve_txt` eta `resolve_dual` konpetitiboki hedging moduan ebazten dute. `NxDomain`-en gainbegiratzean, egileko ukapen erantzun semantika mantentzen da; `resolve_dual`-ek AAAA eta A bilaketa batzitan igortzen ditu, bi-stack lehen pakete konexio atzerapena murrizteko.

### Erantzun iragazia

`is_sane_dns_ip` erantzun helbidea munduko bideragarri publiko tarteetakoan dagoen egiaztatzen du, pribatu sare-tarteak, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo eta ohiko DNS pozoitze hutsune IPak blokeatzen ditu.
