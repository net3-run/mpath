### Kurejesha kwenye kifaa hiki

Kituo cha kurejea hakina ucheleweshaji wa mtandao wala kupoteza pakiti, hutumiwa kuchunguza protokoli, hashi na gharama za diski. Kifaa cha majaribio ni Apple M2 Max (kiini 12, 64 GiB), macOS 27.0.1; `msync` inajiriwa kwa UDP ya kurejea kwenye bandari nne kwa kutumia `serve` na `sync`, huku `rsync 3.5.2` ikikopa direktori ya ndani. Kila kundi hutekelezwa mara 5 kwa mbadala na kuzichukua thamani ya kati; SHA-256 ya jumla inathibitishwa kabla na baada ya uhamishaji, na rekodi za uchunguzi zimezimwa.

`rsync` inatumia `--no-whole-file --modify-window=-1` kwa usawazishaji wa ongezeko ili kuepuka kukosa kubaini marekebisho ya sehemu ya sekunde yanayotokana na muda wa marekebisho wa kiwango cha sekunde unaotumiwa kiasili; `rsync` inatumia `--delete`, huku `msync` ikitumia `--no-gitignore` ili kuendana na `rsync` kwa direktori nzima.

Usawazishaji kamili:

| Hali           | Idadi ya faili |   Kiasi cha data |   msync | rsync -a | Uwiano wa muda |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Mzigo mseto wa faili moja |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Faili ndogo         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Ghala la msimbo chanzo       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Chanzo cha crate       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Kikomo cha kumbukumbu:

| Hali           |   msync |   rsync |
| :------------- | ------: | ------: |
| Mzigo mseto wa faili moja | 568 MiB | 9.2 MiB |
| Faili ndogo         |  26 MiB | 9.3 MiB |
| Ghala la msimbo chanzo       |  74 MiB |  10 MiB |
| Chanzo cha crate       |  85 MiB |  23 MiB |

Usawazishaji wa ongezeko, ambapo 4 KiB zinarekebishwa katika faili kubwa zaidi; katika hali ya faili moja, 1 MiB zaidi zinarekebishwa:

| Hali           |        Kiasi cha mabadiliko |   msync | rsync -a | Uwiano wa muda |
| :------------- | ------------: | ------: | -------: | -----: |
| Mzigo mseto wa faili moja | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Ghala la msimbo chanzo       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Chanzo cha crate       |         4 KiB |   72 ms |   199 ms |  2.76x |

Katika hali ya usawazishaji kamili wa faili moja, kiasi thabiti cha uhamishaji wa `msync` ni takriban 539 MiB, huku `rsync` ikihamisha 1153 MiB ya data asili; maandishi yanayoweza kubanwa hupungua sana baada ya kubanwa kwa zstd, ilhali vipande vya nasibu visivyoweza kubanwa hubaki karibu na ukubwa wao wa awali. Katika hali za ongezeko, `msync` hhamisha tu muhtasari wa vipande na vipande vilivyobadilika vya 24 hadi 62 KiB, huku vipande vingine vikirekusanywa kutoka kwenye faili za zamani za ndani.

Kwa kuwa upana wa bendi wa kituo cha kurejea ni wa kutosha na ucheleweshaji unakaribia sifuri, ujenzi wa ndani wa ongezeko wa `rsync` tayari ni wa kasi vya kutosha; kwa hiyo, katika hali ya ongezeko la faili moja, `msync` ni polepole kuliko `rsync`. Kwenye viungo vya umma, kizuizi cha ongezeko ni ucheleweshaji wa kwenda na kurudi badala ya diski ya ndani; katika hali hiyo, uhamishaji wa `msync` kwa vipande na marekebisho ya faili za ndani vina faida zaidi, kama inavyoonyeshwa na data halisi za mtandao wa umma katika sehemu iliyotangulia.

Kikomo cha kumbukumbu cha `msync` ni kikubwa kuliko cha `rsync`, hasa kutokana na hifadhi ya kurukia kurasa ya `hio` na dirisha la data iliyotumwa ya `mpath`. Kwa sasa, kumbukumbu inahifadhiwa kulingana na thamani ya juu zaidi; baadaye inaweza kupunguzwa kulingana na MTU ya njia na bajeti za data zilizo njiani.

Kujaribu tena:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
