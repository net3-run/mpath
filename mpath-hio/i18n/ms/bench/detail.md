### Perbandingan hujung ke hujung tempatan

Persekitaran penilaian: Apple M2 Max (12 teras, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Daya pemprosesan aliran

Unit dalam jadual ialah `MiB/s`, nilai yang lebih besar adalah lebih baik. Nisbah relatif ialah pelaksanaan semasa dibahagikan dengan pelaksanaan penanda aras yang sepadan:

| Pelaksanaan  | aliran | relatif mpath | relatif tcp | relatif quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Kelewatan pergi balik

Unit dalam jadual ialah `µs`, nilai yang lebih kecil adalah lebih baik:

| Pelaksanaan  | P50 | P95 | relatif mpath P50 | relatif mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Arahan untuk menghasilkan semula:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Data asal: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Laluan panas dalaman

Masa penilaian: 2026-12-01; Apple M2 Max (12 teras, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Salinan sifar dan kumpulan halaman

Unit kelewatan dalam jadual ialah `ns`, unit daya pemprosesan ialah `GiB/s`.

| Laluan                    |   Kelewatan |  Daya pemprosesan |
| ----------------------- | -----: | ----: |
| Kongsi salinan sifar GRO 44 segmen    |  187.2 | 302.0 |
| Salinan GRO 44 segmen          | 1590.4 |  35.6 |
| Kumpulan halaman seal/open 1380 B   |  183.6 |   7.0 |
| Salinan longgokan seal/open 1380 B |  179.3 |   7.2 |

Daya pemprosesan GRO dikira berdasarkan bilangan bait yang dihiris atau disalin, tidak termasuk pemprosesan protokol seterusnya; laluan kumpulan halaman dan longgokan kedua-duanya mengandungi satu kali seal/open yang lengkap.

#### Roda pemasa

Unit jumlah masa dalam jadual ialah `ns`, masa bagi setiap sesi diagihkan secara purata mengikut bilangan sesi.

| Bilangan sesi |    Jumlah masa | Setiap sesi |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP dan TCP

Unit kelewatan dalam jadual ialah `µs`, unit daya pemprosesan ialah `MiB/s`.

| Penanda aras                 |  Kelewatan |  Daya pemprosesan |
| -------------------- | ----: | ----: |
| UDP 64×1380 penghantaran dan penerimaan pukal | 352.0 | 239.3 |
| TCP pergi balik gelung 1380 B  |  37.2 |  70.8 |

#### Kaedah penilaian

Laluan kongsi GRO hanya menghiris paket super 44 segmen, manakala laluan salinan menyalin bilangan bait yang sama; laluan kumpulan halaman dan longgokan kedua-duanya melengkapkan satu kali seal/open 1380 bait. Penanda aras UDP menghantar 64 datagram 1380 bait dalam setiap pusingan dan menerima kesemuanya kembali; penanda aras TCP melengkapkan satu perjalanan pergi balik pada sambungan gelung; roda pemasa melaksanakan satu upsert dan imbasan luput pada 1, 64, 1024, dan 10000 sesi.

#### Penghasilan semula

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
