Qiymətləndirmə vaxtı: 2026-12-01; Apple M2 Max (12 nüvə, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bayt

Cədvəldə gecikmə vahidi `ns`, ötürmə qabiliyyəti vahidi `MiB/s`-dir.

| Alqoritm              |  Gecikmə |   Ötürmə qabiliyyəti |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bayt

Cədvəldə gecikmə vahidi `ns`, ötürmə qabiliyyəti vahidi `MiB/s`-dir.

| Alqoritm              |  Gecikmə |   Ötürmə qabiliyyəti |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bayt

Cədvəldə gecikmə vahidi `ns`, ötürmə qabiliyyəti vahidi `MiB/s`-dir.

| Alqoritm              |  Gecikmə |    Ötürmə qabiliyyəti |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Qiymətləndirmə üsulu

Hər iterasiyada eyni bufer üzərində yerində seal edildikdən sonra open edilir, açıq mətnin uzunluğu yoxlanılır. `ihash obfs` yalnız qarışdırma və bütövlük yoxlaması həyata keçirir; `AES-128-GCM` üçün `aes-gcm` vasitəsilə müstəqil reallaşdırma istifadə olunur; `obfs + AEAD-128` və `obfs + AEGIS-128L` qarışdırma başlığını müvafiq AEAD ilə birləşdirir. AEGIS-in təkrarlanma cədvəli nümunələr arasında əsaqlanır, sayğac isə hər turda artırılır.

### Təkrarlanması

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
