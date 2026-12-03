# Wieloźródłowe rekursywne rozwiązywanie nazw przez DoH

`mpath-doh` implementuje resolver DoH zgodny z RFC 8484 na bazie jednordzeniowego, asynchronicznego środowiska uruchomieniowego [hio](https://atomgit.com/net3/hio), opartego na zakończeniach operacji. Od startu zawiera wbudowane adresy IP bootstrap dla szyfrowanych węzłów chińskich (Alibaba, Tencent, 360) i międzynarodowych (Cloudflare, Google, Quad9), umożliwiając równoległe wyścigi zapytań bez konieczności używania niezaszyfrowanego DNS.

Wewnętrznie dostępność i niskie opóźnienia zapewniają adaptacyjne planowanie zapytań zabezpieczających, pamięć podręczna ograniczona przez TTL oraz filtrowanie zatrutych odpowiedzi. W całej ścieżce przetwarzania nie korzysta z `Arc`, blokad ani operacji atomowych.

## Użycie i interfejsy

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Tworzy resolver wyścigowy z wieloma źródłami, z wbudowanymi statycznymi adresami IP chińskich i międzynarodowych węzłów DoH
    let resolver = DohResolver::new(DohCfg::default());
    // Równolegle rozwiązuje rekordy AAAA i A oraz automatycznie filtruje zatrute odpowiedzi i adresy niepubliczne
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Tworzenie resolvera

`DohResolver::new` tworzy resolver lokalny wątku na podstawie `DohCfg`. Każdy upstream ma przypisaną osobną białą listę adresów IP bootstrap; domyślnie preferowane są węzły chińskie, a węzły różnych operatorów są grupowane i mieszane.

### Metody rozwiązywania nazw

`resolve_a`, `resolve_aaaa`, `resolve_txt` i `resolve_dual` działają w trybie równoległego wyścigu z zapytaniami zabezpieczającymi. W przypadku `NxDomain` zachowywana jest semantyka autorytatywnej odpowiedzi negatywnej; `resolve_dual` wysyła jednocześnie zapytania AAAA i A, skracając czas nawiązania połączenia przy pierwszym pakiecie w sieciach dual-stack.

### Filtrowanie odpowiedzi

`is_sane_dns_ip` sprawdza, czy adres z odpowiedzi należy do globalnie rutowalnych publicznych zakresów adresów, i blokuje prywatne zakresy sieciowe, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo oraz typowe adresy IP czarnych dziur stosowane przy zatruwaniu DNS.
