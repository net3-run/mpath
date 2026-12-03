Одиночный микробенчмарк Criterion (Apple M2 Max (12 ядер, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Каждый образец завершает одно помещение ACK в очередь, одно решение об отправке и одну фиксацию метки времени отправки:

![mpath-cc: время одного решения по каждому режиму拥estion](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Единицы в таблице `ns/op`, чем меньше, тем лучше:

| Режим     | Среднее |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |
