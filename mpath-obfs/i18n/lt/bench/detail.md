Vertinimo laikas: 2026-12-01; Apple M2 Max (12 branduolių, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 baitai

Lentelėje vėlavimo vienetas – `ns`, pralaidumo vienetas – `MiB/s`.

| Algoritmas              |  Vėlavimas |   Pralaidumas |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 baitų

Lentelėje vėlavimo vienetas – `ns`, pralaidumo vienetas – `MiB/s`.

| Algoritmas              |  Vėlavimas |   Pralaidumas |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 baitų

Lentelėje vėlavimo vienetas – `ns`, pralaidumo vienetas – `MiB/s`.

| Algoritmas              |  Vėlavimas |    Pralaidumas |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Vertinimo metodika

Kiekviename iteracijoje tame pačiame buferio bloke vietoje atliekama seal, po to – open, ir patikrinamas atvirto teksto ilgis. `ihash obfs` atlieka tik konfuziją ir vientisumo patikrą; `AES-128-GCM` – tai `aes-gcm` nepriklausoma implementacija; `obfs + AEAD-128` ir `obfs + AEGIS-128L` derina konfuzijos antraštę su atitinkamu AEAD. AEGIS replay lentelė tarp pavyzdžių naudojama iš naujo, o skaitiklis didinamas kiekviename cikle.

### Atkartojimas

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
