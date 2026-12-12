Réamhthástáil mhicrighineachta Criterion ar aon-ghrinn (Apple M2 Max (12 chroí, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Dul ar aghaidh agus ar ais seal+oscló ar an mbabháil chéanna:

![Tótha algartaim éagsúla mpath-obfs de réir fad na bpacéistí](https://x-0.kdns.fr/toIMjfC8eQyrdEw9IETTUrpUdtRg9T7GvhvwsTf7MTU)

Is é `MiB/s` an t-aonad sa tábla; is fearr an luach is airde:

| Algartam              |   64 B |  512 B |  1400 B |
| ----------------- | -----: | -----: | ------: |
| ihash obfs        | 3487.5 | 9627.7 | 11735.4 |
| AES-128-GCM       | 1028.7 | 2124.0 |  2117.4 |
| obfs + AEAD-128   |  934.1 | 1997.9 |  2041.6 |
| obfs + AEGIS-128L |  525.3 | 2853.8 |  4488.5 |
