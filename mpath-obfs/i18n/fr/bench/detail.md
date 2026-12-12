Date d'évaluation : 2026-12-01 ; Apple M2 Max (12 cœurs, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 octets

Unités du tableau : latence en `ns`, débit en `MiB/s`.

| Algorithme              |  Latence |   Débit |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 octets

Unités du tableau : latence en `ns`, débit en `MiB/s`.

| Algorithme              |  Latence |   Débit |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 octets

Unités du tableau : latence en `ns`, débit en `MiB/s`.

| Algorithme              |  Latence |    Débit |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Méthode d'évaluation

Chaque itération effectue un seal puis un open sur place dans le même tampon et vérifie la longueur du texte en clair. `ihash obfs` se limite à la confusion et à la vérification d'intégrité ; `AES-128-GCM` utilise une implémentation indépendante de `aes-gcm` ; `obfs + AEAD-128` et `obfs + AEGIS-128L` combinent l'en-tête de confusion avec l'AEAD correspondant. La table de rejeu d'AEGIS est partagée entre les échantillons, et le compteur est incrémenté à chaque cycle.

### Reproductibilité

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
