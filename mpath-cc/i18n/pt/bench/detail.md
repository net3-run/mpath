Data da avaliação: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latência por modo

A unidade na tabela é `ns/op`; quanto menor, melhor.

| Modo      | Média |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |

### Método de avaliação

Cada modo é primeiro aquecido até o estado estável com 200 pacotes, RTT de 40 ms e carga de 1200 bytes; em seguida, mede-se um ACK, um `decision` e um `on_sent_at`. Os três modos compartilham o mesmo conjunto de entradas, evitando vieses decorrentes do estado do caminho e da ordem das amostras.

### Reprodução

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
