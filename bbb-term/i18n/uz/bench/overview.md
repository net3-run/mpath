Bitta mashinadagi Criterion mikrobenchmarki (Apple M2 Max (12 yadro, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). 200×60 ekranning VT tahlil qilish o‘tkazuvchanligi:

![bbb-term terminalining turli yuklamalar bo‘yicha tahlil o‘tkazuvchanligi](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Jadvaldagi birlik `MiB/s`, qanchalik katta bo‘lsa, shunchalik yaxshi:

| Yuklama                       | O‘tkazuvchanlik |
| --------------- | -----: |
| Takroriy SGR                  |          1039.1 |
| Sof ASCII                     |           700.3 |
| Aralash ANSI/UTF-8            |           673.0 |
| Aylantirib ekranni to‘ldirish |           507.5 |
| Sof CJK                       |           315.8 |
| Aralash CJK                   |           206.3 |

Delta kodlash 19.7 µs, delta dekodlash 30.4 µs, ANSI renderlash 27.5 µs, tugmalarni bashoratlash 44.2 ns.
