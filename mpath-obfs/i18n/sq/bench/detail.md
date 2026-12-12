Koha e testimit: 2026-12-01; Apple M2 Max (12 bërthama, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bajtë

Njësia e vonesës në tabelë është `ns`, ndërsa e rendimentit është `MiB/s`.

| Algoritmi           |  Vonesa |   Rendimenti |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bajtë

Njësia e vonesës në tabelë është `ns`, ndërsa e rendimentit është `MiB/s`.

| Algoritmi           |  Vonesa |   Rendimenti |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bajtë

Njësia e vonesës në tabelë është `ns`, ndërsa e rendimentit është `MiB/s`.

| Algoritmi           |  Vonesa |    Rendimenti |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Metoda e testimit

Në çdo iteracion, kryhet seal dhe open në vend mbi të njëjtin tamis, pastaj kontrollohet gjatësia e tekstit të thjeshtë. `ihash obfs` kryen vetëm maskim dhe kontroll të integritetit; `AES-128-GCM` përdor implementimin e pavarur `aes-gcm`; `obfs + AEAD-128` dhe `obfs + AEGIS-128L` kombinojnë kokën e maskuar me AEAD përkatës. Tabla antireplay e AEGIS ripërdoret ndërmjet mostrave, ndërsa numëruesi rritet çdo raund.

### Ripërsëritja

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
