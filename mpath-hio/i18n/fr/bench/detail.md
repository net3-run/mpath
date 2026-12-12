### Comparaison locale de bout en bout

Environnement d'évaluation : Apple M2 Max (12 cœurs, 64 GiB), macOS aarch64 ; parité `0x325c8c49406cb3d4`.

#### Débit des flux

Unité dans le tableau : `MiB/s` ; plus la valeur est élevée, mieux c'est. Le facteur relatif correspond à l'implémentation actuelle divisée par l'implémentation de référence :

| Implémentation  | stream | relatif à mpath | relatif à tcp | relatif à quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latence aller-retour

Unité dans le tableau : `µs` ; plus la valeur est faible, mieux c'est :

| Implémentation  | P50 | P95 | relatif à mpath P50 | relatif à mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Commande de reproduction :

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Données brutes : [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Chemins chauds internes

Date d'évaluation : 2026-12-01 ; Apple M2 Max (12 cœurs, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zéro-copie et pool de pages

Unité de latence dans le tableau : `ns` ; unité de débit : `GiB/s`.

| Chemin                    |   Latence |  Débit |
| ----------------------- | -----: | ----: |
| GRO partage zéro-copie, 44 segments    |  187.2 | 302.0 |
| GRO copie, 44 segments          | 1590.4 |  35.6 |
| Pool de pages seal/open 1380 B   |  183.6 |   7.0 |
| Copie sur tas seal/open 1380 B |  179.3 |   7.2 |

Le débit GRO est calculé en fonction des octets découpés ou copiés, sans inclure le traitement protocolaire ultérieur ; les chemins du pool de pages et du tas incluent tous deux un cycle complet seal/open.

#### Cycle de temporisation

Unité du temps total dans le tableau : `ns` ; le temps par session est réparti également sur le nombre de sessions.

| Nombre de sessions |    Temps total | Par session |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP et TCP

Unité de latence dans le tableau : `µs` ; unité de débit : `MiB/s`.

| Référence                 |  Latence |  Débit |
| -------------------- | ----: | ----: |
| UDP 64×1380 envoi/réception par lots | 352.0 | 239.3 |
| TCP aller-retour en boucle 1380 B  |  37.2 |  70.8 |

#### Méthode d'évaluation

Le chemin partagé GRO ne découpe qu'un super-paquet en 44 segments, tandis que le chemin de copie reproduit le même nombre d'octets ; les chemins du pool de pages et du tas effectuent tous deux un cycle complet seal/open de 1380 octets. La référence UDP envoie 64 datagrammes de 1380 octets par cycle et les récupère intégralement ; la référence TCP effectue un aller-retour sur une connexion en boucle ; le cycle de temporisation exécute chacun une opération upsert et un balayage d'expiration pour 1, 64, 1024 et 10000 sessions.

#### Reproduction

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
