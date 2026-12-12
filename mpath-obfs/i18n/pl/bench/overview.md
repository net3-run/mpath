Test mikrobenchmarkowy Criterion w trybie offline (Apple M2 Max (12 rdzeni, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Przesłanie w obie strony (seal+open) w tym samym buforze:

![Wydajność poszczególnych algorytmów mpath-obfs w zależności od długości komunikatu](https://x-0.kdns.fr/toIMjfC8eQyrdEw9IETTUrpUdtRg9T7GvhvwsTf7MTU)

Jednostka w tabeli: `MiB/s` – im wyższa wartość, tym lepiej:

| Algorytm           |   64 B |  512 B |  1400 B |
| ----------------- | -----: | -----: | ------: |
| ihash obfs        | 3487.5 | 9627.7 | 11735.4 |
| AES-128-GCM       | 1028.7 | 2124.0 |  2117.4 |
| obfs + AEAD-128   |  934.1 | 1997.9 |  2041.6 |
| obfs + AEGIS-128L |  525.3 | 2853.8 |  4488.5 |
