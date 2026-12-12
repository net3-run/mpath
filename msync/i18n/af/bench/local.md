### Lokale terugsluiting

'n Terugsluitingskakel het geen netwerkvertraging of pakketverlies nie en word gebruik om protokol-, hash- en skyfbelasting waar te neem. Die toetsmasjien is 'n Apple M2 Max (12 kerne, 64 GiB), macOS 27.0.1; `msync` word met vierpoort-UDP-terugsluiting deur `serve` en `sync` uitgevoer, terwyl `rsync 3.5.2` 'n plaaslike gids dupliseer. Elke groep word vyf keer afwisselend uitgevoer en die mediaan word geneem; 'n volledige SHA-256-verifikasie word voor en ná oordrag uitgevoer, en ontledingslokale word deaktiveer.

`rsync` se inkrementele oordrag gebruik `--no-whole-file --modify-window=-1` om te voorkom dat subsekonde-wysigings weens die verstektyd van een sekonde vir wysigingstyd misgekyk word; `rsync` gebruik `--delete`, terwyl `msync` `--no-gitignore` gebruik om met `rsync` se volledige gidsstruktuur ooreen te stem.

Volledige sinchronisering:

| Situasië           | Aantal lêers |   Datavolume |   msync | rsync -a | Tydverhouding |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Een-lêer gemengde las |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Klein lêers         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Bronkode-repository       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate-bron       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Spitsgeheuegebruik:

| Situasië           |   msync |   rsync |
| :------------- | ------: | ------: |
| Een-lêer gemengde las | 568 MiB | 9.2 MiB |
| Klein lêers         |  26 MiB | 9.3 MiB |
| Bronkode-repository       |  74 MiB |  10 MiB |
| crate-bron       |  85 MiB |  23 MiB |

Inkrementele sinchronisering, waar 4 KiB van die grootste lêer herskryf word; in die een-lêersituasie word nog 1 MiB herskryf:

| Situasië           |        Verandering |   msync | rsync -a | Tydverhouding |
| :------------- | ------------: | ------: | -------: | -----: |
| Een-lêer gemengde las | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Bronkode-repository       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate-bron       |         4 KiB |   72 ms |   199 ms |  2.76x |

In die een-lêer, volledige oordrag-situasie oordra `msync` in stabiele toestand ongeveer 539 MiB, terwyl `rsync` die oorspronklike 1153 MiB oordra; saamdrukbare teks word ná zstd-kompressie aansienlik kleiner, terwyl onsaamdrukbare ewekansige blokke basies hul oorspronklike grootte behou. In inkrementele scenario's oordra `msync` slegs 24 tot 62 KiB se bloksamenvattings en veranderingsblokke; die oorblywende blokke word uit die plaaslike ou lêer hergebruik.

Die terugsluitingsbandwydte is voldoende en die vertraging is naby nul, sodat `rsync` se plaaslike inkrementele heropbou reeds vinnig genoeg is; daarom is `msync` stadiger as `rsync` in die inkrementele oordrag van een lêer. Op openbare netwerkverbindings is die inkrementele knelpunt die heen-en-weer-vertraging eerder as die plaaslike skyf; in dié geval bied `msync` se blokgewyse oordrag en plaaslike hergebruik groter voordele, soos getoon deur die werklike openbare-netwerkdata in die vorige afdeling.

`msync` se spitsgeheuegebruik is hoër as dié van `rsync`, hoofsaaklik weens `hio` se ontvangspaginageheue en `mpath` se tussengestuurde venster. Tans word die geheue volgens die spitswaarde toegewys; later kan dit aangepas word volgens die pad-MTU en die aantal tussengestuurde grepe.

Herhaling:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
