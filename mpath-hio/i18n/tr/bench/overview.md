Yerel döngü testi (3 uygulama × 2 senaryo): mpath, QUIC'e göre genel olarak yaklaşık 1,5 kat (akış bant genişliği 1,68 kat, P50 RTT 1,38 kat); TCP'ye göre akış bant genişliği 0,07 kat, P50 RTT 1,45 kat.

![mpath-hio uçtan uca akış bant genişliği ve RTT rakip karşılaştırması](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Rakip karşılaştırması

### Akış bant genişliği

Tablodaki birim `MiB/s`; değer ne kadar yüksekse o kadar iyidir:

| Uygulama  | Akış bant genişliği | mpath'e göre | QUIC'e göre |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Gidiş-dönüş gecikmesi

Tablodaki birim `µs`; değer ne kadar düşükse o kadar iyidir. QUIC/TCP'ye göre format `P50 oranı / P95 oranı` şeklindedir:

| Uygulama  | P50 | P95 | QUIC'e göre (P50/P95) | TCP'ye göre (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Dahili sıcak yol

Tek makine Criterion mikro testi (Apple M2 Max (12 çekirdek, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Sıfır kopyalama ve sayfa havuzu sıcak yolları:

![mpath-hio sıfır kopyalama ve bellek havuzu sıcak yol süreleri](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Tablodaki birim `ns/op`; değer ne kadar düşükse o kadar iyidir:

| Yol                    |   Ortalama |
| ----------------------- | -----: |
| GRO paylaşımlı sıfır kopyalama 44 parça    |  187.2 |
| GRO kopyalama 44 parça          | 1590.4 |
| Sayfa havuzu seal/open 1380 B   |  183.6 |
| Yığın kopyalama seal/open 1380 B |  179.3 |

UDP 64×1380 toplu gönderme-alma 352.0 µs (239.3 MiB/s), TCP döngü RTT 37.2 µs; zamanlama tekerleği oturum başına 11.5 ila 40.6 ns.

Tüm alt başlıklar için metnin sonundaki "Performans Değerlendirmesi Detayları" bölümüne bakın.
