Amser arholiad: 2026-12-01; Apple M2 Max (12 craidd, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bait

Uned oedi ym mhriddau `ns`, uned trawsnewid `MiB/s`.

| Algorithmau              |  Oedi |   Trawsnewid |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bait

Uned oedi ym mhriddau `ns`, uned trawsnewid `MiB/s`.

| Algorithmau              |  Oedi |   Trawsnewid |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bait

Uned oedi ym mhriddau `ns`, uned trawsnewid `MiB/s`.

| Algorithmau              |  Oedi |    Trawsnewid |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Dull arholi

Ym mhob iteriad, sealir ac agorir y un darn byffer yn ei le, gan wirio hyd y testun clir. Dim ond amgylchynu a gwirio cyfanrwydd y mae `ihash obfs` yn eu gwneud; defnyddir gweithrediad annibynnol `aes-gcm` ar gyfer `AES-128-GCM`; mae `obfs + AEAD-128` a `obfs + AEGIS-128L` yn cyfuno'r penawd amgylchynol â'r AEAD cyfatebol. Ail-ddefnyddir tabl ailchwarae AEGIS ymhlith y samplau, a chynyddir y cyfrifydd bob rownd.

### Ail-greu

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
