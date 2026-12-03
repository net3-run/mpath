Kipimo kidogo cha Criterion kwenye mashine moja (Apple M2 Max (cores 12, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Kasi ya upitishaji wa data kwenye safu ya data:

![Kasi ya upitishaji wa data kwenye njia kuu ya utekelezaji wa safu ya data ya mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Kitengo katika jedwali ni `GiB/s`, kiasi kikubwa zaidi ni bora zaidi:

| Mzigo                                                                        | Kasi ya upitishaji |
| ------------------------ | ----: |
| Usimbaji na usimbuaji wa vichwa vya fremu za data                            |              19.93 |
| Kukusanya upya data ya 1 MiB iliyopokelewa nje ya mpangilio kupitia njia nne |               6.99 |
| Urejeshaji wa SACK kwa njia 4 na upotevu wa paketi wa 5%                     |               0.75 |

Operesheni moja: usimbaji na usimbuaji wa kichwa cha fremu 60.8 ns, usimbaji na usimbuaji wa ACK 104.0 ns; mzunguko wa kurudi wa paketi 1k 1.07 ms (1.07 µs/paketi).
