Microbenchmark Criterion pe un singur nod (Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Fiecare eșantion efectuează o singură adăugare a unui ACK în coadă, o singură decizie de transmitere și o singură marcă de timp de transmitere:

![Timpul unei decizii individuale pentru fiecare modul de congestionare în mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Unitatea din tabel este `ns/op`; cu cât este mai mică, cu atât este mai bună:

| Modul     | Medie |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |
