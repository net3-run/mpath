Qiymətləndirmə vaxtı: 2026-12-01; Apple M2 Max (12 nüvə, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Məlumat müstəvisinin gecikməsi

Cədvəldə vahid `ns`, kiçik olduqca daha yaxşıdır; 1k paket loopback nəticələri paket başına hesablanıb.

| Etalon test                                                    |    Ortalama |
| ------------------------ | ----------: |
| Məlumat çərçivəsi başlığının kodlaşdırılması/dekodlaşdırılması |        60.8 |
| ACK çərçivəsinin kodlaşdırılması/dekodlaşdırılması             |       104.0 |
| 1k paket loopback göndərmə/qəbulu (paket başına)               |     1,067.6 |
| 1 MiB məlumatın dörd yol üzrə sıradankənar yenidən yığılması   |   139,725.3 |
| 4 yolda 5% paket itkisi ilə SACK bərpası                       | 1,610,945.6 |

### Məlumat müstəvisinin ötürmə qabiliyyəti

Cədvəldə vahid `GiB/s`, böyük olduqca daha yaxşıdır.

| Etalon test                                                    | Ötürmə qabiliyyəti |
| ------------------------ | ----: |
| Məlumat çərçivəsi başlığının kodlaşdırılması/dekodlaşdırılması |              19.93 |
| 1 MiB məlumatın dörd yol üzrə sıradankənar yenidən yığılması   |               6.99 |
| 4 yolda 5% paket itkisi ilə SACK bərpası                       |               0.75 |

1k paket loopback üçün ötürmə sürəti 0.94 Mpps-dir.

### Qiymətləndirmə metodu

Hər etalon test ayrıca 3 saniyə qızdırılır, sonra 100 nümunə toplanır və ortalama götürülür. Çərçivə başlığı və ACK kodlaşdırılması/dekodlaşdırılması üçün 1300 baytlıq yük istifadə olunur; dörd yollu bərpada 5% paket itkisi və 1.3 MB ümumi həcm sabit saxlanılır; sıradankənar yenidən yığılmada 1 MiB mesajlardan istifadə olunur və hər blok sıradankənar çatır.

### Nəticələrin təkrar alınması

```sh
cargo bench -p mpath-core --bench core_hotpath
```
