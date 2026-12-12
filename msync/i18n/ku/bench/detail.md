Dema nirxandinê: 2026-11-27T04:28:40.131Z; di her koma ceribandinê de, berî û piştî veguhastinê yekrengiya tevahî ya SHA256 tê kontrolkirin.

### local->sea (kanala rsync: ssh)

| Senaryo | msync (s) | Meqdara veguhastinê | Lez (Mbps) | Hejmara ji nû ve şandinê | Rêjeya windabûna pakêtan | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fayla yekane ya nekompresî `.tar.xz` | 3.454 | 16.63 MiB | 40.59 | 8796 | 28.15% | 3.254 | - |
| Fayla yekane ya kompresî `.tar` | 1.001 | 4.54 MiB | 38.23 | 2299 | 52.13% | 4.521 | 0.838 |
| 2290 faylên biçûk ên derkompreskirî | 1.012 | 3.88 MiB | 32.35 | 545 | 17.11% | 4.042 | 0.904 |
| Zêdekirina dawiyê +64 KiB | 0.463 | 77.8 KiB | 1.39 | 0 | 0.00% | 0.851 | 0.553 |
| Zêdekirina navîn +64 KiB | 0.352 | 37.1 KiB | 0.88 | 0 | 0.00% | 0.556 | 0.532 |

### c1->n1 (kanala rsync: ssh)

| Senaryo | msync (s) | Meqdara veguhastinê | Lez (Mbps) | Hejmara ji nû ve şandinê | Rêjeya windabûna pakêtan | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fayla yekane ya nekompresî `.tar.xz` | 1.649 | 16.63 MiB | 119.71 | 1756 | 4.49% | 5.534 | - |
| Fayla yekane ya kompresî `.tar` | 1.284 | 4.54 MiB | 47.24 | 0 | 0.00% | 2.911 | 2.271 |
| 2290 faylên biçûk ên derkompreskirî | 1.462 | 3.93 MiB | 33.85 | 0 | 0.00% | 3.483 | 1.960 |
| Zêdekirina dawiyê +64 KiB | 1.536 | 78.9 KiB | 1.32 | 0 | 0.00% | 1.769 | 1.763 |
| Zêdekirina navîn +64 KiB | 1.008 | 37.5 KiB | 0.59 | 0 | 0.00% | 1.748 | 2.402 |

### c1->sea (kanala rsync: daemon)

| Senaryo | msync (s) | Meqdara veguhastinê | Lez (Mbps) | Hejmara ji nû ve şandinê | Rêjeya windabûna pakêtan | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fayla yekane ya nekompresî `.tar.xz` | 3.926 | 16.63 MiB | 40.58 | 663 | 6.94% | 17.361 | - |
| Fayla yekane ya kompresî `.tar` | 6.092 | 4.54 MiB | 6.79 | 322 | 11.55% | 17.550 | 11.437 |
| 2290 faylên biçûk ên derkompreskirî | 3.393 | 3.95 MiB | 11.38 | 212 | 13.58% | 13.139 | 12.848 |
| Zêdekirina dawiyê +64 KiB | 2.859 | 77.8 KiB | 0.27 | 11 | 12.78% | 7.732 | 10.951 |
| Zêdekirina navîn +64 KiB | 1.777 | 37.5 KiB | 0.24 | 2 | 2.14% | 6.700 | 7.191 |

### c2->n1 (kanala rsync: daemon)

| Senaryo | msync (s) | Meqdara
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Pelê yekane yê ku nayê kompreskirin `.tar.xz` |     2.466 | 16.63 MiB |       85.72 |     60 |  0.00% |       13.237 |             - |
| Pelê yekane yê ku tê kompreskirin `.tar`      |     1.570 |  4.54 MiB |       39.06 |      0 |  0.00% |        8.224 |        10.285 |
| 2290 pelên biçûk ên derxistî |     2.061 |  3.95 MiB |       23.35 |      0 |  0.00% |       11.963 |         9.271 |
| Zêdekirina dawiyê +64 KiB |     1.411 |  77.8 KiB |        0.91 |      0 |  0.00% |       12.039 |        11.979 |
| Zêdekirina navîn +64 KiB |     1.325 |  37.5 KiB |        0.48 |      0 |  0.00% |        8.393 |         8.842 |

### c2->sea (kanala rsync: daemon)

| Senaryo                  | msync (s) |  mîqdara veguhastina xêzî | lez (Mbps) | hejmara ji nû ve şandinê | rêjeya windabûna pakêtan | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fileke yekane ya nekomprimkirî `.tar.xz` |     4.185 | 16.63 MiB |       39.09 |    877 |  7.38% |       22.430 |             - |
| Fileke yekane ya komprimkirî `.tar` |     4.360 |  4.54 MiB |       12.31 |    324 | 16.72% |       10.131 |         7.993 |
| 2290 pelên biçûk ên derxistî |     4.075 |  3.93 MiB |        9.52 |    196 |  3.08% |  >30s (demderbasbûn) |        11.439 |
| Zêdekirina dawiyê +64 KiB |     2.654 |  77.8 KiB |        0.40 |      7 |  4.24% |        7.727 |         8.533 |
| Zêdekirina navîn +64 KiB |     4.153 |  37.5 KiB |        0.09 |      8 | 12.50% |        7.283 |         6.706 |

### n1->sea (kanala rsync: daemon)

| Senaryo                  | msync (s) |  mîqdara veguhastina xêzî | lez (Mbps) | hejmara ji nû ve şandinê | rêjeya windabûna pakêtan | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fileke yekane ya nekomprimkirî `.tar.xz` |     4.879 | 16.63 MiB |       33.60 |    752 |  5.68% |  >30s (demderbasbûn) |             - |
| Fileke yekane ya komprimkirî `.tar` |     5.230 |  4.54 MiB |        9.48 |    308 |  5.04% |  >30s (demderbasbûn) |   >30s (demderbasbûn) |
| 2290 pelên biçûk ên derxistî |     5.028 |  3.94 MiB |        7.64 |    363 | 18.64% |  >30s (demderbasbûn) |   >30s (demderbasbûn) |
| Zêdekirina dawiyê +64 KiB |     3.745 |  78.9 KiB |        0.36 |     10 |  2.56% |        6.884 |         5.211 |
| Zêdekirina navîn +64 KiB |     2.250 |  37.5 KiB |        0.19 |      1 |  1.56% |        9.724 |         4.987 |

### sea->n1 (kanala rsync: daemon)

| Senaryo                  | msync (s) |  mîqdara veguhastina xêzî | lez (Mbps) | hejmara ji nû ve şandinê | rêjeya windabûna pakêtan | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fileke yekane ya nekomprimkirî `.tar.xz` |     3.354 | 16.63 MiB |       43.27 |      0 |  0.00% |        6.266 |             - |
| Fileke yekane ya komprimkirî `.tar` |     3.009 |  4.54 MiB |       13.79 |      0 |  0.00% |        6.375 |         5.793 |
| 2290 pelên biçûk ên derxistî |     2.921 |  3.95 MiB |       11.87 |      0 |  0.00% |        7.944 |         6.678 |
| Zêdekirina dawiyê +64 KiB |     1.673 |  77.8 KiB |        0.41 |      0 |  0.00% |        5.175 |         3.767 |
| Zêdekirina navîn +64 KiB |     1.476 |  37.5 KiB |        0.23 |      0 |  0.00% |        4.878 |         3.764 |

### Modê bê-astengkirinê û piştrastkirina kişandinê

- `--cc smooth` `local->sea`: `s1_incomp.tar.xz` dema `3.255s` girt, veguhastina xêzî `16.63 MiB` bû, SHA256 li hev hat.
- `--cc smooth` `c1->n1`：`s1_incomp.tar.xz` dema `1.642s` girt, veguhastina xêzî `16.63 MiB` bû, SHA256 li hev hat.
- `pull` `local<-sea`：`s1_incomp.tar.xz` dema `1.030s` girt, rêje `136.06 Mbps` bû, SHA256 li hev hat.

### Matrîsa ceribandina 11 hosteyên heterojen (`rs.test`)

| Host    | Platform/Arxîtekture  | Girêka avakirinê | hio_dns + hio_udp | mpath 15 crates |
| :------ | :-------------------- | :------- | :---------------- | :-------------- |
| `local` | Arch Linux x86_64     | local    | PASS              | PASS            |
| `m2`    | macOS arm64           | m2       | PASS              | PASS            |
| `n1`    | Ubuntu arm64          | n1       | PASS              | PASS            |
| `c1`    | NixOS x86_64          | c1       | PASS              | PASS            |
| `c2`    | NixOS x86_64          | c2       | PASS              | PASS            |
| `c3`    | NixOS x86_64          | c3       | PASS              | PASS            |
| `sea`   | Ubuntu x86_64         | local    | PASS              | PASS            |
| `s1`    | NixOS x86_64          | local    | PASS              | PASS            |
| `winyx` | Windows x86_64        | winyx    | PASS              | PASS            |
| `warm`  | Windows arm64         | local    | PASS              | PASS            |
| `6t`    | NixOS arm64 (Android) | local    | PASS              | PASS            |

### Ji nû ve çêkirin û daneyên orîjînal

```sh
bun msync/bench/bench.js
```

Daneyên orîjînal: [msync/bench/result.json](https://atomgit.com/net3/mpath/tree/main/msync/bench/result.json).
