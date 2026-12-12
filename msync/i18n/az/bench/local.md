### Lokal loopback

Loopback kanalında şəbəkə gecikməsi və paket itkisi yoxdur; bu, protokolun, heşin və disk yükünün müşahidəsi üçün istifadə olunur. Test maşını Apple M2 Max (12 nüvə, 64 GiB), macOS 27.0.1-dir; `msync` `serve` və `sync` ilə dörd portlu UDP loopback rejimində işləyir, `rsync 3.5.2` isə lokal kataloqun surətini çıxarır. Hər qrup növbə ilə 5 dəfə işlədilib median nəticə götürülür, ötürmədən əvvəl və sonra tam SHA-256 yoxlanılır, debug loqları söndürülür.

`rsync` artımlı sinxronizasiyada `--no-whole-file --modify-window=-1` istifadə edir ki, standart saniyə dəqiqliyindəki dəyişiklik vaxtı sub-saniyə səviyyəsindəki yenidən yazmaları qaçırmasın; `rsync` `--delete` istifadə edir, `msync` isə tam kataloqu `rsync` ilə uyğunlaşdırmaq üçün `--no-gitignore` istifadə edir.

Tam sinxronizasiya:

| Ssenari        | Fayl sayı | Məlumat həcmi | msync | rsync -a | Vaxt nisbəti |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Qarışıq yüklü tək fayl | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Kiçik fayllar  | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Mənbə anbarı   | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| crate mənbəyi  | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Pik yaddaş istifadəsi:

| Ssenari        | msync | rsync |
| :------------- | ------: | ------: |
| Qarışıq yüklü tək fayl | 568 MiB | 9.2 MiB |
| Kiçik fayllar  | 26 MiB | 9.3 MiB |
| Mənbə anbarı   | 74 MiB | 10 MiB |
| crate mənbəyi  | 85 MiB | 23 MiB |

Artımlı sinxronizasiya: ən böyük faylda 4 KiB yenidən yazılır, tək fayl ssenarisində əlavə olaraq 1 MiB yenidən yazılır:

| Ssenari        | Dəyişiklik həcmi | msync | rsync -a | Vaxt nisbəti |
| :------------- | ------------: | ------: | -------: | -----: |
| Qarışıq yüklü tək fayl | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Mənbə anbarı   | 4 KiB | 78 ms | 129 ms | 1.65x |
| crate mənbəyi  | 4 KiB | 72 ms | 199 ms | 2.76x |

Tək fayllı tam sinxronizasiya ssenarisində `msync`-in sabit vəziyyətdə ötürdüyü həcm təqribən 539 MiB, `rsync` isə ilkin 1153 MiB ötürür; sıxıla bilən mətn zstd ilə əhəmiyyətli dərəcədə kiçilir, sıxıla bilməyən təsadüfi seqmentlər isə demək olar ki, ilkin ölçüsünü saxlayır. Artımlı ssenaridə `msync` yalnız 24–62 KiB həcmində blok xülasəsi və dəyişdirilmiş bloklar ötürür, qalan bloklar lokal köhnə fayldan yenidən istifadə olunur.

Loopback kanalının bufer həcmi kifayətdir, gecikmə isə sıfıra yaxındır; buna görə `rsync`-in lokal artımlı yenidənqurması artıq kifayət qədər sürətlidir və tək fayllı artımlı ssenaridə `msync` `rsync`-dən yavaşdır. Açıq şəbəkə kanalında artımlı sinxronizasiyanın əsas darboğazı lokal disk deyil, gediş-gəliş gecikməsidir; bu halda `msync`-in bloklar üzrə ötürməsi və lokal yenidən istifadəsi daha üstündür — əvvəlki bölmədəki real açıq şəbəkə məlumatlarına baxın.

`msync`-in pik yaddaş istifadəsi `rsync`-dən yüksəkdir; bu, əsasən `hio`-nun qəbul səhifələri hovuzundan və `mpath`-ın yolda olan pəncərəsindən qaynaqlanır. Hazırda pik göstəriciyə uyğun saxlanılır, sonradan yolun MTU-su və yolda olan baytlar əsasında daraldıla bilər.

Təkrar üçün:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
