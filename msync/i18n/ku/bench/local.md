### Loopback-a navxweyî

Di têkiliya loopbackê de derengiya torê û windabûna pakêtan tune ne; ew ji bo çavdêriya protokolê, hashê û lêçûna dîskê tê bikaranîn. Makîneya ceribandinê Apple M2 Max (12 navok, 64 GiB) e, bi macOS 27.0.1; `msync` bi moda `serve` û `sync` li ser çar portên UDP-yê yên loopbackê tê xebitandin, û `rsync 3.5.2` kopîkirina peldanka navxweyî pêk tîne. Her kom 5 caran bi dorê tê xebitandin û nirxa navîn (medyan) tê girtin; berî û piştî veguhastinê SHA-256-ya tevahî tê kontrolkirin, û tomarkirina debugê tê girtin.

`rsync` ji bo veguhastina zêdekirî `--no-whole-file --modify-window=-1` bi kar tîne, da ku guhertinên binî saniyeyê ku ji ber dema guhertinê ya standard a saniyeyî nayên dîtin, neçênin; `rsync` `--delete` bi kar tîne, û `msync` bi `--no-gitignore` peldanka tevahî bi `rsync` ve hevaheng dike.

Hevahengkirina tevahî:

| Senaryo           | Hejmara dosyeyan |   Mezinahiya daneyan |   msync | rsync -a | Rêjeya demê |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Bara tevlihev a yek dosyeyê |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Dosyeyên biçûk         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Depoya koda çavkanî       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Çavkaniya crate       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Bîra herî bilind:

| Senaryo           |   msync |   rsync |
| :------------- | ------: | ------: |
| Bara tevlihev a yek dosyeyê | 568 MiB | 9.2 MiB |
| Dosyeyên biçûk         |  26 MiB | 9.3 MiB |
| Depoya koda çavkanî       |  74 MiB |  10 MiB |
| Çavkaniya crate       |  85 MiB |  23 MiB |

He

| Senaryo        | Mîqdara guhertinê |   msync | rsync -a | Rêjeya demê |
| :------------- | ------------: | ------: | -------: | -----: |
| Bara tevlihev a fileyekê | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Depoya koda çavkanî |         4 KiB |   78 ms |   129 ms |  1.65x |
| Çavkaniya crate |         4 KiB |   72 ms |   199 ms |  2.76x |

Di senaryoya veguhastina tam a fileyekê de, di rewşa stabîl de mîqdara veguhastina rûyê xetê ya `msync` nêzîkî 539 MiB e, lê `rsync` 1153 MiB-a destpêkê vediguhezîne; nivîsên kompres-ker piştî zstd bi awayekî berbiçav biçûk dibin, lê parçeyên tesadufî yên ne-kompres-ker bi qasî mezinahiya xwe ya destpêkê dimînin. Di senaryoya zêdekirî de, `msync` tenê kurtasî û blokkên guhertinê yên 24 heta 62 KiB vediguhezîne; blokkên din ji pelên kevn ên herêmî tên ji nû ve bikaranîn.

Ji ber ku banda loopback têrker e û derengmayîn nêzîkî sifir e, ji nû ve avakirina zêdekirî ya herêmî ya `rsync` jixwe bi lez têr dike; ji ber vê yekê, di veguhastina zêdekirî ya fileyekê de `msync` ji `rsync` hêdîtir e. Di girêdanên tora giştî de, tengahiya veguhastina zêdekirî derengmayîna vegerê ye, ne dîska herêmî; di vê rewşê de, veguhastina li gorî blokan û ji nû ve bikaranîna herêmî ya `msync` avantajdar e, ji bo agahiyên rastîn ên tora giştî li beşa berê binêre.

Bîra herî bilind a `msync` ji ya `rsync` zêdetir e; ev bi giranî ji koma rûpelên wergirtinê ya `hio` û pencereya daneyên di rê de ya `mpath` tê. Niha li gorî nirxa herî bilind tê veqetandin, lê paşê dikare li gorî MTU-ya rê û hejmara byteyên di rê de were kêmkirin.

Ji nû ve çêkirin:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
