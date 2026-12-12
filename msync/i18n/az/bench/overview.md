7 real ictimai şəbəkə kanalını əhatə edən sınaq (4 portlu UDP aqreqasiyası, `rsync` ilə müqayisə; vaxtı aşan kanallar vaxt aşımının aşağı həddinə görə eyni meyarla həndəsi orta `≥` hesabına daxil edilib):

![msync-in bir neçə ev sahibində ictimai şəbəkə ötürmə performansı müqayisəsi](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Sınaq ssenarisi | msync (s) | rsync -a (s) | rsync -az (s) | -a ilə müqayisədə sürətlənmə | -az ilə müqayisədə sürətlənmə |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Sıxışdırıla bilməyən tək fayl `.tar.xz` | 3.24 | ≥10.83 (1 vaxt aşımı) | - | ≥3.34x | - |
| Sıxışdırıla bilən tək fayl `.tar` | 2.62 | ≥8.67 (1 vaxt aşımı) | ≥6.09 (1 vaxt aşımı) | ≥3.31x | ≥2.33x |
| 2290 sayda kiçik açılmış fayl | 2.51 | ≥10.68 (2 vaxt aşımı) | ≥6.49 (1 vaxt aşımı) | ≥4.26x | ≥2.59x |
| Son hissəyə əlavə +64 KiB | 1.74 | 4.52 | 4.16 | 2.60x | 2.39x |
| Aralıq hissəyə əlavə +64 KiB | 1.42 | 4.08 | 3.74 | 2.88x | 2.64x |
