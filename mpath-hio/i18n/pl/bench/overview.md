Testy lokalnej pętli zwrotnej (3 implementacje × 2 scenariusze): mpath osiąga ogólnie ok. 1,5× wyższą wydajność względem QUIC (przepływ strumienia 1,68×, P50 RTT 1,38×), a względem TCP przepływ strumienia wynosi 0,07×, P50 RTT 1,45×.

![Porównanie konkurencji: przepływ strumienia i RTT end-to-end w mpath-hio](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Porównanie z konkurencją

### Przepływ strumienia

Jednostka w tabeli: `MiB/s` — im wyższa wartość, tym lepiej:

| Implementacja  | Przepływ strumienia | Względem mpath | Względem QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Opóźnienie w obie strony

Jednostka w tabeli: `µs` — im niższa wartość, tym lepiej. Względem QUIC/TCP w formacie `stosunek P50 / stosunek P95`:

| Implementacja  | P50 | P95 | Względem QUIC (P50/P95) | Względem TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Wewnętrzne ścieżki krytyczne

Mikrotesty wydajności Criterion na pojedynczym komputerze (Apple M2 Max (12 rdzeni, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Ścieżki krytyczne dla zerokopiowania i puli stron:

![Czas wykonania ścieżek krytycznych dla zerokopiowania i puli pamięci w mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Jednostka w tabeli: `ns/op` — im niższa wartość, tym lepiej:

| Ścieżka                    |   Średnia |
| ----------------------- | -----: |
| Współdzielone zerokopiowanie GRO, 44 segmenty    |  187.2 |
| Kopiowanie GRO, 44 segmenty          | 1590.4 |
| Pula stron seal/open, 1380 B   |  183.6 |
| Kopiowanie ze sterty seal/open, 1380 B |  179.3 |

Masowe wysyłanie i odbieranie UDP (64×1380): 352.0 µs (239.3 MiB/s); RTT pętli zwrotnej TCP: 37.2 µs; taktowanie cykliczne per sesja: 11.5–40.6 ns.

Pełne wyniki poszczególnych testów znajdują się w sekcji „Szczegółowe wyniki testów wydajności" na końcu dokumentu.
