### Loopback locale

Il collegamento loopback non presenta latenza di rete né perdita di pacchetti, e viene utilizzato per osservare il protocollo, l'hashing e l'overhead del disco. La macchina di test è un Apple M2 Max (12 core, 64 GiB) con macOS 27.0.1; `msync` viene eseguito in loopback UDP a quattro porte tramite `serve` e `sync`, mentre `rsync 3.5.2` esegue la copia di una directory locale. Ogni gruppo viene eseguito alternativamente 5 volte e si assume il valore mediano; prima e dopo il trasferimento viene verificata l'integrità completa tramite SHA-256, e i log di debug vengono disattivati.

Per l'incrementale, `rsync` utilizza `--no-whole-file --modify-window=-1`, al fine di evitare che la risoluzione temporale a livello di secondo, tipica della modalità predefinita, faccia sfuggire riscritture a frazioni di secondo; `rsync` utilizza `--delete`, mentre `msync` utilizza `--no-gitignore` per allinearsi a `rsync` nella gestione completa della directory.

Sincronizzazione completa:

| Scenario              | N. file |   Quantità dati |   msync | rsync -a | Rapporto tempi |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Carico misto singolo file |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| File piccoli        |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Repository sorgente |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Sorgente crate      |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Picco di memoria:

| Scenario              |   msync |   rsync |
| :------------- | ------: | ------: |
| Carico misto singolo file | 568 MiB | 9.2 MiB |
| File piccoli        |  26 MiB | 9.3 MiB |
| Repository sorgente |  74 MiB |  10 MiB |
| Sorgente crate      |  85 MiB |  23 MiB |

Sincronizzazione incrementale: vengono riscritte 4 KiB nel file più grande; nello scenario a singolo file viene inoltre riscritto 1 MiB:

| Scenario              |        Quantità modifiche |   msync | rsync -a | Rapporto tempi |
| :------------- | ------------: | ------: | -------: | -----: |
| Carico misto singolo file | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Repository sorgente |         4 KiB |   78 ms |   129 ms |  1.65x |
| Sorgente crate      |         4 KiB |   72 ms |   199 ms |  2.76x |

Nello scenario a singolo file con sincronizzazione completa, `msync` trasferisce in condizioni stazionarie circa 539 MiB, mentre `rsync` trasferisce i 1153 MiB originali; i testi comprimibili si riducono notevolmente dopo la compressione zstd, mentre i blocchi casuali non comprimibili mantengono sostanzialmente la dimensione originale. Negli scenari incrementali, `msync` trasferisce solo i riassunti dei blocchi e i blocchi modificati, per una dimensione compresa tra 24 e 62 KiB; i restanti blocchi vengono riutilizzati dai vecchi file locali.

Con una larghezza di banda loopback abbondante e una latenza prossima allo zero, la ricostruzione incrementale locale di `rsync` è già sufficientemente rapida; per questo motivo, nell'incrementale a singolo file `msync` risulta più lento di `rsync`. Nelle connessioni pubbliche, il collo di bottiglia dell'incrementale è la latenza di andata e ritorno, non il disco locale; in questi casi, il trasferimento a blocchi e il riutilizzo locale di `msync` risultano più vantaggiosi, come mostrato nei dati reali della sezione precedente relativi alle connessioni pubbliche.

Il picco di memoria di `msync` è superiore a quello di `rsync` e deriva principalmente dal pool di pagine di ricezione di `hio` e dalla finestra di byte in transito di `mpath`. Attualmente la memoria viene riservata in base al picco; in futuro potrà essere ridotta in base all'MTU del percorso e ai byte in transito.

Riproducibilità:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
