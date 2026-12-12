Qiymətləndirmə vaxtı: 2026-12-01; Apple M2 Max (12 nüvə, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT təhlili

Cədvəldəki vahid `MiB/s`-dir, nə qədər böyük olsa, bir o qədər yaxşıdır; girişlər hamısı 200×60 ekranın bir kadrıdır.

| Yük                                      | Ötürmə qabiliyyəti |
| --------------------------- | -----: |
| Təkrarlanan SGR                          |             1039.1 |
| Sırf ASCII                               |              700.3 |
| Qarışıq ANSI/UTF-8                       |              673.0 |
| Sürüşən ekran doldurma                   |              507.5 |
| Sırf CJK                                 |              315.8 |
| CJK qarışıq                              |              206.3 |
| Qarışıq ANSI/UTF-8 (snapshot saxlanılır) |              662.9 |

### Diff və render

Cədvəldəki vahid `µs`-dir, nə qədər kiçik olsa, bir o qədər yaxşıdır.

| Əməliyyat                                           |  Orta |
| ------------------------ | ----: |
| Diff kodlaşdırması                                  | 19.67 |
| Diff kodlaşdırması (təkrar istifadə buferinə yazma) | 19.90 |
| Diff gediş-dönüş                                    | 51.40 |
| Diff deKodlaşdırması                                | 30.39 |
| ANSI render                                         | 27.46 |
| Tək hücrə diff kodlaşdırması                        | 0.419 |
| Tək hücrə ANSI render                               | 0.427 |
| Sürüşən diff kodlaşdırması                          | 1.383 |
| Sürüşən ANSI render                                 | 1.202 |

### Proqnoz və vəziyyət sinxronizasiyası

Cədvəldə proqnoz vahidi `ns`-dir, qalan vahidlər `µs`-dir.

| Benchmark                                       |  Orta |
| ---------------------- | ----: |
| Klaviş proqnozu                                 |  44.2 |
| SSP lüğət diff kodlaşdırması                    | 47.91 |
| SSP parça tərs sıra ilə yenidən qurulması 280 B | 88.01 |

### Qiymətləndirmə metodologiyası

VT təhlili əvvəlcədən yaradılmış 200×60 kadrı təkrar-təkrar qidalandıraraq sırf ASCII, CJK, SGR və sürüşən ekran yazılarını örtür; fərqlər və renderləmə tam ekranda və tək hüceyrənin yenidən yazılmasında ayrıca ölçülür; proqnoz ölçməsi bir düymənin növbəyə salınmasını və lokal əks-sədanı ölçür; SSP parçalanması 40 kadrın sıxılmasını və 280 baytın tərs sıralanma ilə yenidən birləşdirilməsini ölçür.

### Təkrarlama

```sh
cargo bench -p bbb-term --bench term_hotpath
```
