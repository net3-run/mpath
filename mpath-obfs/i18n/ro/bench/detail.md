Data evaluării: 2026-12-01; Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 de octeți

Unitatea de latență din tabel este `ns`, iar unitatea de debit este `MiB/s`.

| Algoritm              |  Latență |   Debit |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 de octeți

Unitatea de latență din tabel este `ns`, iar unitatea de debit este `MiB/s`.

| Algoritm              |  Latență |   Debit |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 de octeți

Unitatea de latență din tabel este `ns`, iar unitatea de debit este `MiB/s`.

| Algoritm              |  Latență |    Debit |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Metodă de evaluare

Fiecare iterație efectuează `seal` și apoi `open` pe loc, pe același bloc de buffer, verificând lungimea textului clar. `ihash obfs` realizează doar confuzie și verificare a integrității; `AES-128-GCM` folosește o implementare independentă `aes-gcm`; `obfs + AEAD-128` și `obfs + AEGIS-128L` combină antetul de confuzie cu AEAD-ul corespunzător. Tabelul de retransmitere AEGIS este reutilizat între eșantioane, iar contorul crește cu o unitate la fiecare rundă.

### Reproducere

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
