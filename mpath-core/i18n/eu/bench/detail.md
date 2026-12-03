Ebaluazioaren data: 2026-12-01; Apple M2 Max (12 nukleo, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Datu-planoaren latentzia

Taulan `ns` unitatea erabiltzen da; zenbat eta txikiagoa, hobe; 1k paketeen itzulibidea pakete bakoitzeko batez bestekotzat hartu da.

| Benchmark                                                | Batez bestekoa |
| ------------------------ | ----------: |
| Datu-markoaren goiburuaren kodetzea eta deskodetzea      |           60.8 |
| ACK markoaren kodetzea eta deskodetzea                   |          104.0 |
| 1k pakete itzulibideko bidalketa eta harrera (paketeko)  |        1,067.6 |
| 1 MiB lau bidetatik desordenan birmuntatzea              |      139,725.3 |
| SACK berreskurapena 4 bidetan eta % 5 pakete-galerarekin |    1,610,945.6 |

### Datu-planoaren emaria

Taulan `GiB/s` unitatea erabiltzen da; zenbat eta handiagoa, hobe.

| Benchmark                                                | Emaria |
| ------------------------ | ----: |
| Datu-markoaren goiburuaren kodetzea eta deskodetzea      |  19.93 |
| 1 MiB lau bidetatik desordenan birmuntatzea              |   6.99 |
| SACK berreskurapena 4 bidetan eta % 5 pakete-galerarekin |   0.75 |

1k paketeen itzulibidearen emaria 0.94 Mpps da.

### Ebaluazio-metodoa

Benchmark bakoitza bere banaka 3 segundoz aurreberotu da; ondoren, 100 lagin bildu eta batez bestekoa kalkulatu da. Goiburuaren eta ACK markoaren kodetze-deskodetzean 1300 byte-ko karga erabili da; lau bideetako berreskurapenean % 5eko pakete-galera eta 1.3 MB-ko guztizkoa finkatu dira; desordenako birmuntatzean 1 MiB-ko mezuak erabili dira, eta bloke bakoitza desordenan iritsi da.

### Erreproduzitzea

```sh
cargo bench -p mpath-core --bench core_hotpath
```
