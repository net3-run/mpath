# Multizdrojové rekurzívne rozkladanie DoH

`mpath-doh` je implementácia DoH rozkladača podľa RFC 8484 postavená na jednordiočkovom asynchrónnom runtime [hio](https://atomgit.com/net3/hio). Pri spustení obsahuje preddefinované bootstrap IP adresy šifrovaných uzlov – domá-cich (Ali, Tencent, 360) aj medzinárodných (Cloudflare, Google, Quad9) – čím umožňuje súbežné závodné rozkladanie bez plaintext DNS.

Interné adaptívne hedgeované plánovanie, TTL ohraničená vyrovnávacia pamäť a filter proti otrave DNS zaisťujú dostupnosť a nízku latenciu. Celý reťazec nepoužíva `Arc`, zámky ani atómové operácie.

## Použitie a rozhranie

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Vytvorenie multizdrojového závodného rozkladača s preddefinovanými statickými IP adresami domá-cich a medzinárodných DoH uzlov
    let resolver = DohResolver::new(DohCfg::default());
    // Súbežné rozkladanie AAAA a A záznamov s automatickým odfiltrúvaním otravy a adries mimo public rozsahu
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Vytvorenie rozkladača

`DohResolver::new` vytvorí vláknomiestny rozkladač na základe `DohCfg`. Každý upstream má viazaný nezávislý allowlist bootstrap IP adries; domáce uzly majú predvolene prednosť a sú rozptýlené podľa skupín viacerých operátorov.

### Metódy rozkladania

`resolve_a`, `resolve_aaaa`, `resolve_txt` aj `resolve_dual` fungujú ako súbežné hedgeované závodné požiadavky. Pri `NxDomain` sa zachováva sémantika autoritatívnej zápornej odpovede; `resolve_dual` súčasne odosiela AAAA aj A dopyty, čím znižuje latenciu prvej pakety pri dual-stack pripojení.

### Filtrácia odpovedí

`is_sane_dns_ip` overuje, či IP adresa v odpovedi spadá do globálne routovateľného public rozsahu – blokuje súkromné siete, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo a bežné DNS otravovacie IP adresy typu blackhole.
