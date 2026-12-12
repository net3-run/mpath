Baholash vaqti: 2026-12-01; Apple M2 Max (12 yadro, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bayt

Jadvaldagi kechikish birligi `ns`, oʻtkazish qobiliyati birligi `MiB/s`.

| Algoritm              |  Kechikish |   Oʻtkazish qobiliyati |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bayt

Jadvaldagi kechikish birligi `ns`, oʻtkazish qobiliyati birligi `MiB/s`.

| Algoritm              |  Kechikish |   Oʻtkazish qobiliyati |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bayt

Jadvaldagi kechikish birligi `ns`, oʻtkazish qobiliyati birligi `MiB/s`.

| Algoritm              |  Kechikish |    Oʻtkazish qobiliyati |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Baholash usuli

Har bir iteratsiyada bir buferning oʻzida joyida seal qilinadi, soʻng open qilinadi va ochiq matn uzunligi tekshiriladi. `ihash obfs` faqat obfuskatsiya va yaxlitlik tekshiruvini bajaradi; `AES-128-GCM` `aes-gcm` mustaqil implementatsiyasidan foydalanadi; `obfs + AEAD-128` va `obfs + AEGIS-128L` obfuskatsiya sarlavhasini tegishli AEAD bilan birlashtiradi. AEGIS’ning qayta oʻynatish jadvali namunalar orasida qayta ishlatiladi, hisoblagich har bir raundda oshiriladi.

### Qayta hosil qilish

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
