Yksikkoneella suoritettu Criterion-mikrobench (Apple M2 Max (12 ydintä, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Jokaisessa näytteessä suoritetaan yksi ACK-jonottaminen, yksi lähetyspäätös ja yksi lähetysaikaleima:

![mpath-cc:n eri tukosmoodien yksittäisen päätöksen kestoaika](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Taulukon yksikkö on `ns/op` – pienempi on parempi:

| Moodi     | Keskiarvo |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |
