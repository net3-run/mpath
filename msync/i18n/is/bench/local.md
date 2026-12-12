### Staðbundin hringrás

Hringrásartenging hefur hvorki netseinka né pakkaþjón og er notuð til að fylgjast með samskiptareglum, hásningu og diskanotkun. Prófunartækið er Apple M2 Max (12 kjarna, 64 GiB), macOS 27.0.1; `msync` keyrir hringrás á fjögurra höfða UDP með `serve` og `sync`, en `rsync 3.5.2` afritar staðbundna möppu. Hver hópur keyrir fimm sinnum víxlandi og miðgildið er tekið; SHA-256 er skráð yfir allt gagnamagnið fyrir og eftir flutning, og villuleitskýringar eru slökktar af.

`rsync` notar `--no-whole-file --modify-window=-1` í aukningu til að koma í veg fyrir að sjálfgefin sekúndunákvæmni breytingartíma sleppi undan skráningu á undirsektu breytingum; `rsync` notar `--delete`, en `msync` notar `--no-gitignore` til að samræma við `rsync` með fullri möppu.

Full samstilling:

| Aðstæður       | Fjöldi skráa |   Gagnamagn |   msync | rsync -a | Tímahlutfall |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Blandað álag, ein skrá |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Smáskrár       |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Kóðageymsla    |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate-frumgagn |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Hámarksminni:

| Aðstæður       |   msync |   rsync |
| :------------- | ------: | ------: |
| Blandað álag, ein skrá | 568 MiB | 9.2 MiB |
| Smáskrár       |  26 MiB | 9.3 MiB |
| Kóðageymsla    |  74 MiB |  10 MiB |
| crate-frumgagn |  85 MiB |  23 MiB |

Aukningarsamstilling, 4 KiB breytt í stærstu skránni; í einni skrártilviki er aukalega 1 MiB breytt:

| Aðstæður       |        Breytingarmagn |   msync | rsync -a | Tímahlutfall |
| :------------- | ------------: | ------: | -------: | -----: |
| Blandað álag, ein skrá | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Kóðageymsla    |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate-frumgagn |         4 KiB |   72 ms |   199 ms |  2.76x |

Í fullsamstillingu með einni skrá nær `msync` um 539 MiB í stöðugu flutningi, en `rsync` flytur upphaflegu 1153 MiB; samþjappaður texti minnkar verulega eftir zstd, en ósamþjappaðir tilviljanakenndir hlutar haldast nánast á upphaflegri stærð. Í aukningatilvikum flytur `msync` aðeins 24 til 62 KiB af köflusamantektum og breyttum köflum; hinum köflunum er endurnýtt úr gömlu skránni á staðnum.

Hringrásarböndbreiddin er nægileg og seinkunin nær núlli, svo staðbundin aukningarsamstilling `rsync` er þegar nógu fljótleg; þess vegna er `msync` hægtari en `rsync` í aukningu með einni skrá. Á almennu neti er flöskuháls aukningarsamstillingar ferðatími fram og aftur, ekki staðbundinn diskur; þá er kaflaflutningur og staðbundin endurnýting `msync` hagstæðari, sjá raungögn almenna netsins í fyrra kafla.

Hámarksminni `msync` er hærra en hjá `rsync`, einkum vegna móttöku-síðubúðar `hio` og ferðavindugs `mpath`. Minnið er nú haldið samkvæmt hámarki; síðar er hægt að þrengja það eftir MTU leiðar og fjölda gagna á ferð.

Endurgerð:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
