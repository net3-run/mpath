Over 7 reelle offentlige nettverkslenker (4-porters UDP-aggregering, sammenlignet med `rsync`; lenker med timeout regnes med nedre grense for timeout i samme geometriske gjennomsnitt `≥`):

![msync: Ytelsesammenligning ved overføring mellom flere maskiner over offentlig nettverk](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testscenario              | msync (s) |   rsync -a (s) | rsync -az (s) | Akselerasjon mht. -a | Akselerasjon mht. -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Ukomprimerbar enkeltfil `.tar.xz` |      3.24 | ≥10.83 (1 timeout) |             - |       ≥3.34x |             - |
| Komprimerbar enkeltfil `.tar`      |      2.62 |  ≥8.67 (1 timeout) | ≥6.09 (1 timeout) |       ≥3.31x |        ≥2.33x |
| 2290 små filer etter utpakking     |      2.51 | ≥10.68 (2 timeouts) | ≥6.49 (1 timeout) |       ≥4.26x |        ≥2.59x |
| Inkremental endring på slutten +64 KiB |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Inkremental endring midtveis +64 KiB |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
