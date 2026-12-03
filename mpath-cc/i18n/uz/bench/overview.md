Bitta kompyuterda o‘tkazilgan Criterion mikrobenchmarki (Apple M2 Max (12 yadro, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Har bir namunada ACKni navbatga kiritish, yuborish to‘g‘risida qaror qabul qilish va yuborish vaqt tamg‘asini qayd etish bir martadan bajariladi:

![mpath-cc uchun turli tirbandlik rejimlarida bitta qaror qabul qilishga ketadigan vaqt](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Jadvaldagi birlik `ns/op`, qiymat qancha kichik bo‘lsa, shuncha yaxshi:

| Rejim     | O‘rtacha |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |
