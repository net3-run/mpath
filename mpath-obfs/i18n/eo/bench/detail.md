Tempo de taksado: 2026-12-01; Apple M2 Max (12 koroj, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bajtoj

La unuo de latenco en la tabelo estas `ns`, kaj tiu de trapaso estas `MiB/s`.

| Algoritmo              |  Latenco |   Trapaso |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bajtoj

La unuo de latenco en la tabelo estas `ns`, kaj tiu de trapaso estas `MiB/s`.

| Algoritmo              |  Latenco |   Trapaso |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bajtoj

La unuo de latenco en la tabelo estas `ns`, kaj tiu de trapaso estas `MiB/s`.

| Algoritmo              |  Latenco |    Trapaso |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Metodo de taksado

En ĉiu iteracio, oni enloke seal-as kaj poste open-as sur la sama bufero, validante la longon de la klarteksto. `ihash obfs` faras nur konfuzadon kaj integriĉekontrolon; `AES-128-GCM` uzas sendependan realigon de `aes-gcm`; `obfs + AEAD-128` kaj `obfs + AEGIS-128L` kombinas la konfuzan kapon kun la respektiva AEAD. La ripeta tabelo de AEGIS estas reuzata inter la specimenoj, kaj la nombrilo kreskas en ĉiu rondo.

### Reproducto

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
