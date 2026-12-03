Micro-benchmark Criterion sur une seule machine (Apple M2 Max (12 cœurs, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Débit d'analyse VT pour un écran 200×60 :

![Débit d'analyse du terminal bbb-term selon les charges](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Unité du tableau : `MiB/s`, plus la valeur est élevée, mieux c'est :

| Charge                |  Débit |
| --------------- | -----: |
| SGR répété            | 1039.1 |
| ASCII pur             |  700.3 |
| ANSI/UTF-8 mixte      |  673.0 |
| Défilement frénétique |  507.5 |
| CJK pur               |  315.8 |
| CJK mixte             |  206.3 |

Encodage différentiel 19.7 µs, décodage différentiel 30.4 µs, rendu ANSI 27.5 µs, prédiction de frappe 44.2 ns.
