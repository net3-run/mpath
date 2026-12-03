Адзіночны Criterion-мікрабенчмарк (Apple M2 Max (12 ядроў, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Кожны ўзор выконвае адно размяшчэнне ACK у чаргу, адно рашэнне пра адпраўку і адзін часавы штамп адпраўкі:

![Час аднаго рашэння ў кожным рэжыме кангесцыі mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Адзінкі ў табліцы `ns/op`, менш — лепш:

| Рэжым     | Сярэдняя |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |
