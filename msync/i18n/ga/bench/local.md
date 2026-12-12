### Ciorcal seachbhóthair áitiúil

Níl moill líonra ná caillteán páicéid ag an nasc ciorclaithe; úsáidtear é chun prótacail, hashanna agus osmháin diosca a bhreathnú. Is é Apple M2 Max (12 chroí, 64 GiB) an t-inneall tástála, le macOS 27.0.1; ritear `msync` ar chiorcal UDP ceithre phort trí `serve` agus `sync`, agus déanann `rsync 3.5.2` cóipeáil áitiúil cumrais. Rítear gach grúpa 5 huaire ar bhealach malartach agus glactar leis an meánluach; déantar SHA-256 iomlán a sheiceáil roimh agus tar éis an tarchurtha, agus múchtaíonn na logaí deascáin.

Úsáideann `rsync` `--no-whole-file --modify-window=-1` don tarchur méadaitheach, chun gan athruithe fo-shoicind a mheas ar an am athraithe a thomhaistear in soicindí mar rogha réamhshocraithe; úsáideann `rsync` `--delete`, agus úsáideann `msync` `--no-gitignore` chun an chumrais iomlána a chomhchuibhriú le `rsync`.

Sioncronú iomlán:

| Cás              | Líon comhaid |   Méid sonraí |   msync | rsync -a | Cóimheas ama |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Ualach measctha aonchomhaid |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Comhaid bheaga  |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Stór cód foinse |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Foinse crate    |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Cuimhne uasta:

| Cás              |   msync |   rsync |
| :------------- | ------: | ------: |
| Ualach measctha aonchomhaid | 568 MiB | 9.2 MiB |
| Comhaid bheaga  |  26 MiB | 9.3 MiB |
| Stór cód foinse |  74 MiB |  10 MiB |
| Foinse crate    |  85 MiB |  23 MiB |

Sioncronú méadaitheach: athraítear 4 KiB den chomhad is mó, agus sa chás aonchomhaid athraítear 1 MiB eile:

| Cás              |        Méid athraithe |   msync | rsync -a | Cóimheas ama |
| :------------- | ------------: | ------: | -------: | -----: |
| Ualach measctha aonchomhaid | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Stór cód foinse |         4 KiB |   78 ms |   129 ms |  1.65x |
| Foinse crate    |         4 KiB |   72 ms |   199 ms |  2.76x |

Sa chás sioncronaithe iomláin aonchomhaid, is é thart ar 539 MiB an méid tarchurtha seasta ag `msync`, agus tarchuireann `rsync` an 1153 MiB bunaidh; tar éis zstd a chur i bhfeidhm ar theacsa in-comhbhrú, laghdaítear é go mór, agus fanann na codanna randamacha nach féidir a gcomhbhrú a dhéanamh beagnach ar an méid bunaidh. Sa chás méadaitheach, ní tharchuireann `msync` ach achoimrí bloic agus bloic athraithe idir 24 agus 62 KiB; athúsáidtear na bloic eile ón seanchomhad áitiúil.

Tá leathannas an chiorclaithe leordhóthanach agus tá an moill gar do nialas; mar sin tá athbhunú méadaitheach áitiúil `rsync` tapa go leor cheana féin, agus tá sioncronú méadaitheach aonchomhaid `msync` níos moille ná `rsync`. Ar nasc poiblí, is í an moill dul agus filleadh, seachas an diosca áitiúil, an srian mhéadaitheach; sa chás sin, tá tarchur de bhloic agus athúsáid áitiúil `msync` níos fearr, mar a fheictear i sonraí iarbhír líonra poiblí an roinn roimhe seo.

Tá cuimhne uasta `msync` níos airde ná `rsync`, go príomha mar gheall ar pholl leathanaigh glactha `hio` agus ar fhuinneog `mpath` atá i mbun iompair. Faoi láthair, coinnítear de réir na huasteorainne; ina dhiaidh sin, féadfar é a laghdú de réir MTU an páthair agus na mbaithe atá i mbun iompair.

Atáirgthe:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
