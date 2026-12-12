Tástáil áitiúil ar an gcearclúb (3 chur i bhfeidhm × 2 chineál cás): i gcomparáid le QUIC, tá mpath thart ar 1.5 oiread san iomlán (gnóthachan srutha 1.68 oiread, P50 RTT 1.38 oiread); i gcomparáid le TCP, is é 0.07 oiread an gnóthachan srutha agus 1.45 oiread an P50 RTT.

![Comparáid ghnóthachain srutha ceann-cheann agus RTT idir mpath-hio agus iomaitheoirí](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Comparáid iomaitheoireachta

### Gnóthachan srutha

Is é `MiB/s` an t-aonad sa tábla; dá airde an luach, is ea is fearr:

| Cur i bhfeidhm  | Gnóthachan srutha | I gcomparáid le mpath | I gcomparáid le QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Moill ciorcalaithe

Is é `µs` an t-aonad sa tábla; dá ísle an luach, is ea is fearr. Is é `cóimheas P50 / cóimheas P95` an fhoirmle i gcomparáid le QUIC/TCP:

| Cur i bhfeidhm  | P50 | P95 | I gcomparáid le QUIC (P50/P95) | I gcomparáid le TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Bealaí te inmheánacha

Mionbhunchomhardú Criterion ar aon uirlis (Apple M2 Max (12 chroí, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Bealaí te na gnóthachain nialais agus na poill leathanach:

![Am a thógann bealaí te na gnóthachain nialais agus na poill chuimhne i mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Is é `ns/op` an t-aonad sa tábla; dá ísle an luach, is ea is fearr:

| Bealach                    |   Meánluach |
| ----------------------- | -----: |
| GRO gnóthachan nialais comhroinnte, 44 mhír    |  187.2 |
| GRO cóipeáil, 44 mhír          | 1590.4 |
| Poill leathanach seal/open, 1380 B   |  183.6 |
| Cóipeáil staca seal/open, 1380 B |  179.3 |

Seoladh/glacadh batchach UDP 64×1380: 352.0 µs (239.3 MiB/s); RTT cearclúb TCP: 37.2 µs; rothair ama in aghaidh an tseisiúin: 11.5 go 40.6 ns.

Féach "Mionsonraí an mheastóireachta feidhmíochta" ag deireadh an téacs do na rannáin iomlána.
