### Kohalik loopback

Loopback-ühenduses puuduvad võrguviivitus ja pakettide kadu, mistõttu kasutatakse seda protokolli, hästitamise ja kettakulu jälgimiseks. Testmasin on Apple M2 Max (12 tuuma, 64 GiB), macOS 27.0.1; `msync` töötab loopback-keskkonnas nelja pordiga UDP-režiimis `serve` ja `sync`, `rsync 3.5.2` teostab kohaliku kataloogi kopeerimist. Iga rühm käivitatakse vaheldumisi viis korda, võetakse mediaanväärtus; enne ja pärast ülekanne kontrollitakse täielikku SHA-256 kontrollsummat ning debugimislogid on keelatud.

`rsync` kasutab inkrementaalses režiimis parameetreid `--no-whole-file --modify-window=-1`, et vältida vaikimisi sekundipõhise muutmisaega põhinevate millisekundipõhiste muudatuste määramata jäämist; `rsync` kasutab parameetrit `--delete`, `msync` aga parameetrit `--no-gitignore`, et kataloogid oleksid `rsync`-iga täielikult kooskõlas.

Täielik sünkroonimine:

| Stsenaarium         | Failide arv |   Andmemaht |   msync | rsync -a | Aegade suhe |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Üks fail, segakoormus |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Väikesed failid     |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Lähtekoodi hoidla   |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Crate'i allikas     |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Mälu tipuväärtused:

| Stsenaarium         |   msync |   rsync |
| :------------- | ------: | ------: |
| Üks fail, segakoormus | 568 MiB | 9.2 MiB |
| Väikesed failid     |  26 MiB | 9.3 MiB |
| Lähtekoodi hoidla   |  74 MiB |  10 MiB |
| Crate'i allikas     |  85 MiB |  23 MiB |

Inkrementaalne sünkroonimine: kirjutatakse üle suurima faili 4 KiB; ühe faili stsenaariumis kirjutatakse lisaks üle 1 MiB:

| Stsenaarium         |        Muudatuste maht |   msync | rsync -a | Aegade suhe |
| :------------- | ------------: | ------: | -------: | -----: |
| Üks fail, segakoormus | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Lähtekoodi hoidla   |         4 KiB |   78 ms |   129 ms |  1.65x |
| Crate'i allikas     |         4 KiB |   72 ms |   199 ms |  2.76x |

Ühe faili täieliku sünkroonimise stsenaariumis on `msync`-i stabiilse joone ülekanne maht umbes 539 MiB, `rsync` aga üle kannab algse 1153 MiB suuruse andmemahtu; tihendatav tekst väheneb zstd-ga töötlemisel märkimisväärselt, tihendamatu juhuslik andmestik säilitab peaaegu algse suuruse. Inkrementaalses stsenaariumis kannab `msync` üle ainult 24–62 KiB suuruseid tükivõtmeid ja muudetud tükke, ülejäänud tükid taaskasutatakse kohalikust vanast failist.

Loopback-ühenduse läbilaskevõime on piisav ja viivitus peaaegu null, mistõttu on `rsync`-i kohalik inkrementaalne ümberehitus juba piisavalt kiire; seetõttu on ühe faili inkrementaalses režiimis `msync` aeglasem kui `rsync`. Avaliku internetiühenduse inkrementaalse sünkroonimise kitsaskoht on edasi-tagasi viivitus, mitte kohalik kett; sellisel juhul on `msync`-i tükkide kaupa ülekanne ja kohalik taaskasutus eelisemad, vt eelmises jaotises esitatud reaalsete avaliku internetiühenduse andmeid.

`msync`-i mälu tipuväärtus on `rsync`-i omast kõrgem, peamiselt `hio` vastuvõtulehtede puhvri ja `mpath`-i liikvelolevate andmete akna tõttu. Praegu jäetakse mälu tipuväärtuse järgi; tulevikus saab seda kitsendada teepõhise MTU ja liikvelolevate baitide põhjal.

Reproduktsioon:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
