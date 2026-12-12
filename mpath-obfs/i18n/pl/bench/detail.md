Czas testu: 2026-12-01; Apple M2 Max (12 rdzeni, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bajty

Jednostka opóźnienia w tabeli: `ns`, jednostka przepustowości: `MiB/s`.

| Algorytm          |  Opóźnienie |   Przepustowość |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bajtów

Jednostka opóźnienia w tabeli: `ns`, jednostka przepustowości: `MiB/s`.

| Algorytm          |  Opóźnienie |   Przepustowość |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bajtów

Jednostka opóźnienia w tabeli: `ns`, jednostka przepustowości: `MiB/s`.

| Algorytm          |  Opóźnienie |    Przepustowość |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Metodyka testu

W każdej iteracji na tym samym buforze wykonywane są operacje seal i open in-place, a następnie weryfikowana jest długość tekstu jawnego. `ihash obfs` zajmuje się wyłącznie maskowaniem i weryfikacją integralności; `AES-128-GCM` korzysta z niezależnej implementacji `aes-gcm`; `obfs + AEAD-128` i `obfs + AEGIS-128L` łączą nagłówek maskujący z odpowiednim AEAD. Tabela odtwarzania AEGIS jest współdzielona między próbkami, a licznik jest zwiększany w każdej rundzie.

### Reprodukcja

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
