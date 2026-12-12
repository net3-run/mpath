Jaribio halisi la loopback kwenye kifaa hiki (utekelezaji 3 × hali 2): mpath ni takriban mara 1.5 kwa ujumla dhidi ya QUIC (mwendo wa mtiririko mara 1.68, P50 RTT mara 1.38); dhidi ya TCP, mwendo wa mtiririko ni mara 0.07 na P50 RTT ni mara 1.45.

![Ulinganisho na washirika wa mwendo wa mtiririko mwisho-kwa-mwisho na RTT wa mpath-hio](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Ulinganisho na washirika

### Mwendo wa mtiririko

Kitengo katika jedwali ni `MiB/s`; thamani kubwa zaidi ni bora:

| Utekelezaji  | Mwendo wa mtiririko | Ikilinganishwa na mpath | Ikilinganishwa na QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Ucheleweshaji wa kwenda-kurudi

Kitengo katika jedwali ni `µs`; thamani ndogo zaidi ni bora. Muundo wa ulinganisho dhidi ya QUIC/TCP ni `uwiano wa P50 / uwiano wa P95`:

| Utekelezaji  | P50 | P95 | Ikilinganishwa na QUIC (P50/P95) | Ikilinganishwa na TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Njia za ndani za kasi

Jaribio dogo la Criterion kwenye kifaa kimoja (Apple M2 Max (kiini 12, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Njia za kasi za zero-copy na ghala la kurasa:

![Muda wa njia za kasi za zero-copy na ghala la kumbukumbu wa mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Kitengo katika jedwali ni `ns/op`; thamani ndogo zaidi ni bora:

| Njia                    |   Wastani |
| ----------------------- | -----: |
| GRO zero-copy ya pamoja, vipande 44    |  187.2 |
| GRO nakala, vipande 44          | 1590.4 |
| Ghala la kurasa seal/open 1380 B   |  183.6 |
| Nakala ya heap seal/open 1380 B |  179.3 |

Uchukuzi na utumaji wa jumla wa UDP 64×1380 umechukua 352.0 µs (239.3 MiB/s); RTT ya loopback ya TCP ni 37.2 µs; kila kikao cha mzunguko wa muda ni 11.5 hadi 40.6 ns.

Maelezo yote ya kina yupo katika "Maelezo ya Tathmini ya Utendaji" mwishoni mwa hati.
