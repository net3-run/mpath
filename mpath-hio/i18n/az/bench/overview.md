Yerli dövrə üzrə real ölçmə (3 reallaşdırma × 2 ssenari növü): mpath QUIC-ə nisbətən ümumi göstəricidə təxminən 1.5 dəfədir (axın məhsuldarlığı 1.68 dəfə, P50 RTT 1.38 dəfə), TCP axın məhsuldarlığına nisbətən 0.07 dəfə, P50 RTT-yə nisbətən isə 1.45 dəfədir.

![mpath-hio ucdan-uca axın məhsuldarlığı və RTT-nin rəqiblərlə müqayisəsi](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Rəqiblərlə müqayisə

### Axın məhsuldarlığı

Cədvəldə vahid `MiB/s`-dir, dəyər nə qədər böyükdürsə, bir o qədər yaxşıdır:

| Reallaşdırma  | Axın məhsuldarlığı | mpath-a nisbətən | QUIC-ə nisbətən |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Gediş-gəliş gecikməsi

Cədvəldə vahid `µs`-dir, dəyər nə qədər kiçikdirsə, bir o qədər yaxşıdır. QUIC/TCP-yə nisbət formatı `P50 nisbəti / P95 nisbəti` şəklindədir:

| Reallaşdırma  | P50 | P95 | QUIC-ə nisbətən (P50/P95) | TCP-yə nisbətən (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Daxili isti yol

Bir maşında Criterion mikrobenchmarkı (Apple M2 Max (12 nüvə, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Sıfır köçürmə və səhifə buferinin isti yolları:

![mpath-hio sıfır köçürmə və yaddaş buferi isti yollarının icra müddəti](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Cədvəldə vahid `ns/op`-dir, nə qədər kiçikdirsə, bir o qədər yaxşıdır:

| Yol                    |   Orta qiymət |
| ----------------------- | -----: |
| GRO paylaşılan sıfır köçürmə 44 seqment    |  187.2 |
| GRO köçürmə 44 seqment          | 1590.4 |
| Səhifə buferi seal/open 1380 B   |  183.6 |
| Heyp köçürməsi seal/open 1380 B |  179.3 |

UDP 64×1380 toplu göndərmə-alma 352.0 µs (239.3 MiB/s), TCP dövrə RTT-si 37.2 µs; taymer çarxı hər sessiya üçün 11.5 ilə 40.6 ns arasındadır.

Tam bölmələr üçün məqalənin sonundakı「Performans qiymətləndirməsinin təfərrüatları」bölməsinə baxın.
