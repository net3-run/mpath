Paikallinen silmukumittaus (3 toteutusta × 2 skenaariotyyppiä): mpath on kokonaisuutena noin 1,5-kertainen QUIC:ään verrattuna (virtausläpäisy 1,68-kertainen, P50 RTT 1,38-kertainen), TCP:n virtausläpäisy 0,07-kertainen ja P50 RTT 1,45-kertainen.

![mpath-hion päädystä päähän -virtausläpäisy ja RTT kilpailijavertailu](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Kilpailijavertailu

### Virtausläpäisy

Taulukon yksikkö on `MiB/s`; mitä suurempi arvo, sitä parempi:

| Toteutus  | Virtausläpäisy | suhteessa mpathiin | suhteessa QUICiin |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Meno-paluuviive

Taulukon yksikkö on `µs`; mitä pienempi arvo, sitä parempi. QUIC/TCP -suhdemuoto on `P50-suhde / P95-suhde`:

| Toteutus  | P50 | P95 | suhteessa QUICiin (P50/P95) | suhteessa TCP:seen (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Sisäinen kuumapolku

Yhden koneen Criterion-mikrobench (Apple M2 Max, 12 ydintä, 64 GiB; macOS arm64; `rustc 1.102.0-nightly`). Nollakopiointi- ja sivupoolin kuumat polut:

![mpath-hion nollakopiointi- ja muistipoolin kuumapolkien kesto](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Taulukon yksikkö on `ns/op`; mitä pienempi, sitä parempi:

| Polku                    |   Keskiarvo |
| ----------------------- | -----: |
| GRO jaettu nollakopiointi, 44 segmenttiä    |  187.2 |
| GRO-kopiointi, 44 segmenttiä          | 1590.4 |
| Sivupooli seal/open, 1380 B   |  183.6 |
| Pinokopiointi seal/open, 1380 B |  179.3 |

UDP:n 64×1380-erälähetys ja -vastaanotto kestävät 352,0 µs (239,3 MiB/s), TCP-silmukan RTT on 37,2 µs; ajastuspyörä kuluttaa 11,5–40,6 ns yhteyskohtaisesti.

Täydelliset erittelyt löytyvät dokumentin lopusta kohdasta »Suorituskykytestien yksityiskohdat«.
