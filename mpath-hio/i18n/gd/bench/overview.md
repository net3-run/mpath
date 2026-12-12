Deuchainn fhèin-ri-fhillte ionadail (3 dòighean-implementachaidh × 2 sheòrsa de shuidheachadh): tha mpath mu 1.5 uiread nas fheàrr airson QUIC gu h-iomlan (1.68 uiread airson toradh srutha, 1.38 uiread airson P50 RTT), agus airson TCP tha toradh srutha 0.07 uiread agus P50 RTT 1.45 uiread.

![Coimeas farpaiseach air toradh srutha agus RTT ceann-ri-ceann mpath-hio](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Coimeas farpaiseach

### Toradh srutha

Is e `MiB/s` an t-aonad sa chlàr; mar as àirde an luach, ’s ann as fheàrr:

| Dòigh-implementachaidh  | Toradh srutha | An coimeas ri mpath | An coimeas ri QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Dàil cuairt is tilleadh

Is e `µs` an t-aonad sa chlàr; mar as lugha an luach, ’s ann as fheàrr. Tha am fòrmat airson coimeas ri QUIC/TCP mar `co-mheas P50 / co-mheas P95`:

| Dòigh-implementachaidh  | P50 | P95 | An coimeas ri QUIC (P50/P95) | An coimeas ri TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Slighean teasa a-staigh

Mion-benchmark Criterion air aon inneal (Apple M2 Max (12 chridhe, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Slighean teasa gun leth-bhreac agus stòras-pàirce:

![Ùine a chaithear air slighean teasa gun leth-bhreac agus stòras-cuimhne mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Is e `ns/op` an t-aonad sa chlàr; mar as lugha, ’s ann as fheàrr:

| Slighe                    |   Meadhan |
| ----------------------- | -----: |
| GRO co-roinnte gun leth-bhreac 44 earrann    |  187.2 |
| GRO le leth-bhreac 44 earrann          | 1590.4 |
| Stòras-pàirce seal/open 1380 B   |  183.6 |
| Leth-bhreac bhon chruach seal/open 1380 B |  179.3 |

Cuir is gabhail nam baisgean UDP 64×1380 352.0 µs (239.3 MiB/s), RTT cearcall-taobh TCP 37.2 µs; cuibhle-tìm 11.5 gu 40.6 ns gach seisean.

Tha na h-earrannan iomlana rim faicinn aig deireadh an teacsa ann an “Mion-fhiosrachadh measadh coileanaidh”.
