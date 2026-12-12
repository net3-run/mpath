Meritve lokalne zanke (3 implementacije × 2 vrsti scenarijev): mpath doseže približno 1,5-krat v primerjavi z QUIC (pretok tokov 1,68-krat, P50 RTT 1,38-krat); pri TCP je pretok tokov 0,07-krat, P50 RTT pa 1,45-krat.

![Primerjava mpath-hio s konkurenčnimi rešitevmi: končni končni pretok tokov in RTT](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Primerjava konkurenčnih rešitev

### Pretok tokov

Enota v tabeli je `MiB/s`; večja vrednost je boljša:

| Implementacija  | Pretok tokov | V primerjavi z mpath | V primerjavi z QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Dvojna zamuda

Enota v tabeli je `µs`; manjša vrednost je boljša. Oblika za primerjavo z QUIC/TCP je `razmerje P50 / razmerje P95`:

| Implementacija  | P50 | P95 | V primerjavi z QUIC (P50/P95) | V primerjavi z TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Notranja topla pot

Mikrotest Criterion na eni gostiteljski napravi (Apple M2 Max (12 jeder, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Toplota poti pri kopiranju brez kopiranja in bazenu strani:

![Časovna poraba toplih poti pri kopiranju brez kopiranja in pomnilniškem bazenu v mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Enota v tabeli je `ns/op`; manjša vrednost je boljša:

| Pot                    |   Povprečje |
| ----------------------- | -----: |
| Skupno kopiranje brez kopiranja GRO, 44 segmentov    |  187,2 |
| Kopiranje GRO, 44 segmentov          | 1590,4 |
| Bazena strani seal/open 1380 B   |  183,6 |
| Kopiranje iz gomile seal/open 1380 B |  179,3 |

Masovno pošiljanje in sprejemanje UDP-ja 64×1380 v 352,0 µs (239,3 MiB/s); RTT zanke TCP 37,2 µs; čas urnika na sejo 11,5 do 40,6 ns.

Popoln razčlenjen pregled je na koncu dokumenta v razdelku »Podrobnosti ocenjevanja zmogljivosti«.
