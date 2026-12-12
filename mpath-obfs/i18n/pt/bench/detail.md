Data de avaliação: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bytes

Na tabela, a unidade de latência é `ns` e a de throughput é `MiB/s`.

| Algoritmo              |  Latência |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bytes

Na tabela, a unidade de latência é `ns` e a de throughput é `MiB/s`.

| Algoritmo              |  Latência |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bytes

Na tabela, a unidade de latência é `ns` e a de throughput é `MiB/s`.

| Algoritmo              |  Latência |    Throughput |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Método de avaliação

A cada iteração, realiza-se seal e open in-place no mesmo bloco de buffer, verificando o comprimento do texto simples. O `ihash obfs` executa apenas ofuscação e verificação de integridade; o `AES-128-GCM` utiliza uma implementação independente do `aes-gcm`; o `obfs + AEAD-128` e o `obfs + AEGIS-128L` combinam o cabeçalho ofuscado com o AEAD correspondente. A tabela de replay do AEGIS é reutilizada entre as amostras, e o contador é incrementado a cada rodada.

### Reprodução

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
