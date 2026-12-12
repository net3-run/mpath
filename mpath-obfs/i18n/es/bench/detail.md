Fecha de evaluación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bytes

Latencia en la tabla en `ns`, rendimiento en `MiB/s`.

| Algoritmo           |  Latencia |   Rendimiento |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bytes

Latencia en la tabla en `ns`, rendimiento en `MiB/s`.

| Algoritmo           |  Latencia |   Rendimiento |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bytes

Latencia en la tabla en `ns`, rendimiento en `MiB/s`.

| Algoritmo           |  Latencia |    Rendimiento |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Método de evaluación

En cada iteración, se ejecuta `seal` y `open` in situ sobre el mismo búfer, verificando la longitud del texto plano. `ihash obfs` solo realiza ofuscación y verificación de integridad; `AES-128-GCM` emplea una implementación independiente de `aes-gcm`; `obfs + AEAD-128` y `obfs + AEGIS-128L` combinan el encabezado de ofuscación con el AEAD correspondiente. La tabla de replay de AEGIS se reutiliza entre muestras y el contador se incrementa en cada ronda.

### Reproducción

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
