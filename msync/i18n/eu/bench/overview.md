7 sare publiko benetako esteketan zehar (4 atako UDP biltzea, `rsync`-ekin alderatuta; denbora-muga gainditzen duten estekak denbora-mugaren behe-mugaren arabera kontuan hartuta, kritario bereko batezbesteko geometrikoan `≥`):

![msync hainbat ostalarien sare publikoko transferentzia-errendimenduaren alderaketa](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Proba-egoera | msync (s) | rsync -a (s) | rsync -az (s) | -a-rekiko azelerazioa | -az-rekiko azelerazioa |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Konprimatu ezin daitekeen fitxategi bakarra `.tar.xz` |      3.24 | ≥10.83 (1 denbora-muga) |             - |       ≥3.34x |             - |
| Konprimatu daitekeen fitxategi bakarra `.tar` |      2.62 |  ≥8.67 (1 denbora-muga) | ≥6.09 (1 denbora-muga) |       ≥3.31x |        ≥2.33x |
| Deskonprimatutako 2290 fitxategi txiki |      2.51 | ≥10.68 (2 denbora-muga) | ≥6.49 (1 denbora-muga) |       ≥4.26x |        ≥2.59x |
| Amaierako gehigarria +64 KiB |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Erdiko gehigarria +64 KiB |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
