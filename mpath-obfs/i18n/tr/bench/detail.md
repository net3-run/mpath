Değerlendirme zamanı: 2026-12-01; Apple M2 Max (12 çekirdek, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bayt

Tablodaki gecikme birimi `ns`, bant genişliği birimi `MiB/s`.

| Algoritma              |  Gecikme |   Bant Genişliği |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bayt

Tablodaki gecikme birimi `ns`, bant genişliği birimi `MiB/s`.

| Algoritma              |  Gecikme |   Bant Genişliği |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bayt

Tablodaki gecikme birimi `ns`, bant genişliği birimi `MiB/s`.

| Algoritma              |  Gecikme |    Bant Genişliği |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Değerlendirme yöntemi

Her yinelemede aynı tampon üzerinde yerinde seal ardından open işlemi uygulanarak düz metin uzunluğu doğrulanır. `ihash obfs` yalnızca karıştırma ve bütünlük doğrulaması yapar; `AES-128-GCM` bağımsız `aes-gcm` implementasyonu kullanır; `obfs + AEAD-128` ve `obfs + AEGIS-128L` karıştırma başlığını ilgili AEAD ile birleştirir. AEGIS'in yeniden oynatma tablosu örnekler arasında yeniden kullanılır, sayaç her turda artırılır.

### Tekrarlanabilirlik

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
