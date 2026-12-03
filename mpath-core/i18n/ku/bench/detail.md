Dema nirxandinê: 2026-12-01; Apple M2 Max (12 navok, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Derengiya qata daneyan

Yekîneyên di tabloyê de `ns` ne; çiqas piçûktir ewqas çêtir e; ji bo geroka 1k pakêtan nirx li gorî her pakêtê tê navgînkirin.

| Pîvan                                                           |       Navîn |
| ------------------------ | ----------: |
| Kodkirin û dekodkirina serê çarçoveya daneyan                   |        60.8 |
| Kodkirin û dekodkirina çarçoveya ACK                            |       104.0 |
| Şandin û wergirtina geroka 1k pakêtan (ji bo her pakêtê)        |     1,067.6 |
| Ji nû ve birêkûpêkkirina 1 MiB ya çar rêyan bi rêzeke nerêkûpêk |   139,725.3 |
| Vegerandina SACK ya 4 rêyan bi 5% windabûna pakêtan             | 1,610,945.6 |

### Rêjeya derbasbûnê ya qata daneyan

Yekîneyên di tabloyê de `GiB/s` ne; çiqas mezintir ewqas çêtir e.

| Pîvan                                                           | Rêjeya derbasbûnê |
| ------------------------ | ----: |
| Kodkirin û dekodkirina serê çarçoveya daneyan                   |             19.93 |
| Ji nû ve birêkûpêkkirina 1 MiB ya çar rêyan bi rêzeke nerêkûpêk |              6.99 |
| Vegerandina SACK ya 4 rêyan bi 5% windabûna pakêtan             |              0.75 |

Geroka 1k pakêtan 0.94 Mpps ye.

### Rêbaza nirxandinê

Her pîvan bi serbixwe 3 çirkeyan tê germkirin, paşê 100 nimûne têne berhevkirin û navîn tê girtin. Ji bo kodkirin û dekodkirina serê çarçoveyê û ACK-ê barek 1300 baytan tê bikaranîn; di vegerandina çar rêyan de 5% windabûna pakêtan û tevahiya 1.3 MB têne sabîtkirin; ji nû ve birêkûpêkkirina nerêkûpêk peyamek 1 MiB bikar tîne û her blok bi rêzeke nerêkûpêk digihê.

### Ji nû ve çêkirin

```sh
cargo bench -p mpath-core --bench core_hotpath
```
