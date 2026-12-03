Date d'évaluation : 2026-12-01 ; Apple M2 Max (12 cœurs, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Analyse VT

Unité dans le tableau : `MiB/s`, plus élevé est meilleur ; chaque entrée correspond à une frame d'un écran 200×60.

| Charge                               |  Débit |
| --------------------------- | -----: |
| SGR répétés                          | 1039.1 |
| ASCII pur                            |  700.3 |
| ANSI/UTF-8 mixte                     |  673.0 |
| Défilement plein écran               |  507.5 |
| CJK pur                              |  315.8 |
| CJK mixte                            |  206.3 |
| ANSI/UTF-8 mixte (instantané retenu) |  662.9 |

### Différences et rendu

Unité dans le tableau : `µs`, plus bas est meilleur.

| Opération                                                 | Moyenne |
| ------------------------ | ----: |
| Encodage des différences                                  |   19.67 |
| Encodage des différences (écriture dans tampon réutilisé) |   19.90 |
| Aller-retour de différences                               |   51.40 |
| Décodage des différences                                  |   30.39 |
| Rendu ANSI                                                |   27.46 |
| Encodage des différences d'une cellule                    |   0.419 |
| Rendu ANSI d'une cellule                                  |   0.427 |
| Encodage des différences de défilement                    |   1.383 |
| Rendu ANSI de défilement                                  |   1.202 |

### Prédiction et synchronisation d'état

Unité pour la prédiction dans le tableau : `ns` ; autres unités : `µs`.

| Référence                                      | Moyenne |
| ---------------------- | ----: |
| Prédiction de frappe                           |    44.2 |
| Encodage des différences SSP avec dictionnaire |   47.91 |
| Réassemblage inverse de fragments SSP 280 B    |   88.01 |

### Méthode d'évaluation

L'analyse VT alimente de manière répétée des frames 200×60 pré-générées, couvrant ASCII pur, CJK, SGR et défilement plein écran ; les différences et le rendu sont mesurés séparément sur un écran complet et sur une modification de cellule unique ; la prédiction mesure la mise en file d'une frappe et l'écho local ; les fragments SSP mesurent la compression de 40 frames et le réassemblage inverse de 280 octets.

### Reproduction

```sh
cargo bench -p bbb-term --bench term_hotpath
```
