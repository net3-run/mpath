Kupitia minyororo 7 halisi za mtandao wa umma (ushirikishaji wa UDP wa vifunguo 4, ikilinganishwa na `rsync`; minyororo zilizo zikitaa muda zinahesabiwa kulingana na mpaka wa chini wa muda wa kutaa kwenye wastani wa kijiometri wa kiwango kilekile `≥`):

![Ulinganishaji wa utendaji wa usafirishaji wa mtandao wa umma kwa mashine nyingi wa msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Hali ya majaribio                 | msync (s) |   rsync -a (s) | rsync -az (s) | Uharakisho dhidi ya -a | Uharakisho dhidi ya -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Faili moja isiyo na msongamano `.tar.xz` |      3.24 | ≥10.83 (1 ilipita muda) |             - |       ≥3.34x |             - |
| Faili moja inayoweza msongamano `.tar`      |      2.62 |  ≥8.67 (1 ilipita muda) | ≥6.09 (1 ilipita muda) |       ≥3.31x |        ≥2.33x |
| Faili ndogo 2290 zilizotolewa kutoka msongamano        |      2.51 | ≥10.68 (2 zilipita muda) | ≥6.49 (1 ilipita muda) |       ≥4.26x |        ≥2.59x |
| Ongezeko la mwisho +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Ongezeko la katikati +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
