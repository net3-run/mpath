Trasna 7 ghrúpa naisc fhíor-phoiblí idirlín (comhtháthú UDP 4 phort, i gcomparáid le `rsync`; áirítear naisc a sháraíonn an t-am teoranta ag an teorainn íochtair den am teoranta sa mheán geoiméadrach den chineál céanna `≥`):

![Comparáid ar fheidhmíocht aistrithe poiblí idirlín msync ar iliomad hostaí](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Cás tástála                 | msync (s) |   rsync -a (s) | rsync -az (s) | Luathú i gcomparáid le -a | Luathú i gcomparáid le -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Comhad aonair nach féidir a chomhbhrú `.tar.xz` |      3.24 | ≥10.83 (1 sáraíocht ama) |             - |       ≥3.34x |             - |
| Comhad aonair is féidir a chomhbhrú `.tar`      |      2.62 |  ≥8.67 (1 sáraíocht ama) | ≥6.09 (1 sáraíocht ama) |       ≥3.31x |        ≥2.33x |
| 2290 comhad beag díchomhbhrúite        |      2.51 | ≥10.68 (2 sháraíocht ama) | ≥6.49 (1 sáraíocht ama) |       ≥4.26x |        ≥2.59x |
| Méadú deiridh +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Méadú idirmheánach +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
