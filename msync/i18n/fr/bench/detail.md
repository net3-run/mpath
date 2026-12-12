Heure de l'évaluation : 2026-11-27T04:28:40.131Z ; pour chaque groupe de tests, la cohérence SHA256 de l'ensemble des données a été vérifiée avant et après la transmission.

### local->sea (canal rsync : ssh)

| Scénario                     | msync (s) |  Volume transmis | Débit (Mbps) | Retransmissions | Taux de perte | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fichier unique non compressé `.tar.xz` |     3,454 | 16,63 MiB |       40,59 |   8796 | 28,15 % |        3,254 |             - |
| Fichier unique compressé `.tar`      |     1,001 |  4,54 MiB |       38,23 |   2299 | 52,13 % |        4,521 |         0,838 |
| 2290 petits fichiers décompressés        |     1,012 |  3,88 MiB |       32,35 |    545 | 17,11 % |        4,042 |         0,904 |
| Incrément en fin de fichier +64 KiB         |     0,463 |  77,8 KiB |        1,39 |      0 |  0,00 % |        0,851 |         0,553 |
| Incrément au milieu du fichier +64 KiB         |     0,352 |  37,1 KiB |        0,88 |      0 |  0,00 % |        0,556 |         0,532 |

### c1->n1 (canal rsync : ssh)

| Scénario                     | msync (s) |  Volume transmis | Débit (Mbps) | Retransmissions | Taux de perte | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fichier unique non compressé `.tar.xz` |     1,649 | 16,63 MiB |      119,71 |   1756 |  4,49 % |        5,534 |             - |
| Fichier unique compressé `.tar`      |     1,284 |  4,54 MiB |       47,24 |      0 |  0,00 % |        2,911 |         2,271 |
| 2290 petits fichiers décompressés        |     1,462 |  3,93 MiB |       33,85 |      0 |  0,00 % |        3,483 |         1,960 |
| Incrément en fin de fichier +64 KiB         |     1,536 |  78,9 KiB |        1,32 |      0 |  0,00 % |        1,769 |         1,763 |
| Incrément au milieu du fichier +64 KiB         |     1,008 |  37,5 KiB |        0,59 |      0 |  0,00 % |        1,748 |         2,402 |

### c1->sea (canal rsync : daemon)

| Scénario                     | msync (s) |  Volume transmis | Débit (Mbps) | Retransmissions | Taux de perte | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fichier unique non compressé `.tar.xz` |     3,926 | 16,63 MiB |       40,58 |    663 |  6,94 % |       17,361 |             - |
| Fichier unique compressé `.tar`      |     6,092 |  4,54 MiB |        6,79 |    322 | 11,55 % |       17,550 |        11,437 |
| 2290 petits fichiers décompressés        |     3,393 |  3,95 MiB |       11,38 |    212 | 13,58 % |       13,139 |        12,848 |
| Incrément en fin de fichier +64 KiB         |     2,859 |  77,8 KiB |        0,27 |     11 | 12,78 % |        7,732 |        10,951 |
| Incrément au milieu du fichier +64 KiB         |     1,777 |  37,5 KiB |        0,24 |      2 |  2,14 % |        6,700 |         7,191 |

### c2->n1 (canal rsync : daemon)

| Scénario                     | msync (s) |  Volume transmis | Débit (Mbps) | Retransmissions | Taux de perte | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fichier unique non compressé `.tar.xz` |     2,466 | 16,63 MiB |       85,72 |     60 |  0,00 % |       13,237 |             - |
| Fichier unique compressé `.tar`      |     1,570 |  4,54 MiB |       39,06 |      0 |  0,00 % |        8,224 |        10,285 |
| 2290 petits fichiers décompressés        |     2.061 |  3.95 MiB |       23.35 |      0 |  0.00% |       11.963 |         9.271 |
| Incrément final +64 KiB         |     1.411 |  77.8 KiB |        0.91 |      0 |  0.00% |       12.039 |        11.979 |
| Incrément intermédiaire +64 KiB         |     1.325 |  37.5 KiB |        0.48 |      0 |  0.00% |        8.393 |         8.842 |

### c2->sea (canal rsync : daemon)

| Scénario                     | msync (s) |  Volume transféré | Débit (Mbps) | Nombre de retransmissions | Taux de perte de paquets | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fichier unique non compressible `.tar.xz` |     4.185 | 16.63 MiB |       39.09 |    877 |  7.38% |       22.430 |             - |
| Fichier unique compressible `.tar`      |     4.360 |  4.54 MiB |       12.31 |    324 | 16.72% |       10.131 |         7.993 |
| 2290 petits fichiers décompressés        |     4.075 |  3.93 MiB |        9.52 |    196 |  3.08% |  >30s (délai dépassé) |        11.439 |
| Incrément final +64 KiB         |     2.654 |  77.8 KiB |        0.40 |      7 |  4.24% |        7.727 |         8.533 |
| Incrément intermédiaire +64 KiB         |     4.153 |  37.5 KiB |        0.09 |      8 | 12.50% |        7.283 |         6.706 |

### n1->sea (canal rsync : daemon)

| Scénario                     | msync (s) |  Volume transféré | Débit (Mbps) | Nombre de retransmissions | Taux de perte de paquets | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fichier unique non compressible `.tar.xz` |     4.879 | 16.63 MiB |       33.60 |    752 |  5.68% |  >30s (délai dépassé) |             - |
| Fichier unique compressible `.tar`      |     5.230 |  4.54 MiB |        9.48 |    308 |  5.04% |  >30s (délai dépassé) |   >30s (délai dépassé) |
| 2290 petits fichiers décompressés        |     5.028 |  3.94 MiB |        7.64 |    363 | 18.64% |  >30s (délai dépassé) |   >30s (délai dépassé) |
| Incrément final +64 KiB         |     3.745 |  78.9 KiB |        0.36 |     10 |  2.56% |        6.884 |         5.211 |
| Incrément intermédiaire +64 KiB         |     2.250 |  37.5 KiB |        0.19 |      1 |  1.56% |        9.724 |         4.987 |

### sea->n1 (canal rsync : daemon)

| Scénario                     | msync (s) |  Volume transféré | Débit (Mbps) | Nombre de retransmissions | Taux de perte de paquets | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Fichier unique non compressible `.tar.xz` |     3.354 | 16.63 MiB |       43.27 |      0 |  0.00% |        6.266 |             - |
| Fichier unique compressible `.tar`      |     3.009 |  4.54 MiB |       13.79 |      0 |  0.00% |        6.375 |         5.793 |
| 2290 petits fichiers décompressés        |     2.921 |  3.95 MiB |       11.87 |      0 |  0.00% |        7.944 |         6.678 |
| Incrément final +64 KiB         |     1.673 |  77.8 KiB |        0.41 |      0 |  0.00% |        5.175 |         3.767 |
| Incrément intermédiaire +64 KiB         |     1.476 |  37.5 KiB |        0.23 |      0 |  0.00% |        4.878 |         3.764 |

### Mode fluide et vérification par récupération

- `--cc smooth` `local->sea` : `s1_incomp.tar.xz` a pris `3.255s`, transfert réseau de `16.63 MiB`, SHA256 identique.
- `--cc smooth` `c1->n1` : `s1_incomp.tar.xz` a pris `1.642s`, transfert linéaire de `16.63 MiB`, SHA256 identique.
- `pull` `local<-sea` : `s1_incomp.tar.xz` a pris `1.030s`, débit de `136.06 Mbps`, SHA256 identique.

### Matrice de tests sur 11 hôtes hétérogènes (`rs.test`)

| Hôte    | Plateforme/Architecture | Nœud de build | hio_dns + hio_udp | mpath 15 crates |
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

### Reproductibilité et données brutes

```sh
bun msync/bench/bench.js
```

Données brutes : [msync/bench/result.json](https://atomgit.com/net3/mpath/tree/main/msync/bench/result.json).
