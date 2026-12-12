### Lokaleko loopbacka

Loopback-linkeak ez dute sare-atzerapenik edo pakete-galerrarik, eta protokoloak, hastatzeak eta disko-kargak behatzeko erabiltzen dira. Proba-makina Apple M2 Max bat da (12 nukleo, 64 GiB), macOS 27.0.1rekin; `msync` `serve` eta `sync` bidez lau atabaleko UDP loopbackan exekutatzen da, eta `rsync 3.5.2` bidez direktorio lokala kopiatzen da. Talde bakoitza 5 aldiz txandaka exekutatzen da eta mediana hartzen da; transferentziaren aurretik eta ondoren, datu guztien SHA-256 egiaztapena egiten da, eta depurazio-erregistroak desgaituta daude.

`rsync`-en inkrementalean `--no-whole-file --modify-window=-1` erabiltzen da, lehenetsitako segundo-mailako aldaketa-denborak milisegundoko berridazketak hautematea saihesteko; `rsync`-ek `--delete` erabiltzen du, eta `msync`-ek `--no-gitignore` erabiltzen du `rsync`-en direktorio osoarekin bat etortzeko.

Sinkronizazio osoa:

| Kasua              | Fitx. kop. | Datu-kop. |   msync | rsync -a | Denb.-erl. |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Fitxa bakarreko karga mistoa | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Fitx txikiak        | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Kode-biltegia       | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| crate-iturria       | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Gailur-memoria:

| Kasua              | msync    | rsync    |
| :------------- | ------: | ------: |
| Fitxa bakarreko karga mistoa | 568 MiB | 9.2 MiB |
| Fitx txikiak        | 26 MiB | 9.3 MiB |
| Kode-biltegia       | 74 MiB | 10 MiB |
| crate-iturria       | 85 MiB | 23 MiB |

Sinkronizazio inkrementala: fitxa handienean 4 KiB berridazten dira, eta fitxa bakarreko kasuan beste 1 MiB berridazten da:

| Kasua              | Aldaketa-kop. | msync    | rsync -a | Denb.-erl. |
| :------------- | ------------: | ------: | -------: | -----: |
| Fitxa bakarreko karga mistoa | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Kode-biltegia       | 4 KiB       | 78 ms | 129 ms | 1.65x |
| crate-iturria       | 4 KiB       | 72 ms | 199 ms | 2.76x |

Fitxa bakarreko sinkronizazio osoaren kasuan, `msync`-en egoera egonkorreko lineako transferentzia-kopurua 539 MiB ingurukoa da, eta `rsync`-ek 1153 MiB jatorrizko transferitzen ditu; konprimitu daitekeen testua zstd bidez nabarmen txikitzen da, eta konprimitu ezin diren ausazko atalek bere jatorrizko tamaina mantentzen dute ia. Inkrementalean, `msync`-ek 24tik 62 KiB arteko bloke-laburpenak eta aldaketa-blokeak baino ez ditu transferitzen; gainerako blokeak fitxa zahar lokaletik berrerabiltzen dira.

Loopbackaren banda-zabalera nahikoa denez eta atzerapena zero hurbil dagoenez, `rsync`-en berreraikuntza inkremental lokala nahikoa azkarra da; horregatik, fitxa bakarreko inkrementalean `msync` `rsync` baino motelagoa da. Sare publikoko linkeen inkrementalaren muga joan-etorriko atzerapena da, ez lokaleko diskoa; kasu horretan, `msync`-en blokeka transferentziak eta berrerabilera lokala abantailatsuagoak dira, aurreko ataleko sare publikoko datu errealak ikusita.

`msync`-en gailur-memoria `rsync`-ena baino handiagoa da, batez ere `hio`-ren jasotze-orri-biltegia eta `mpath`-en bidean dauden byteen leihoagatik. Gaur egun, gailuraren arabera gordetzen da; aurrerago, bidearen MTUaren eta bidean dauden byteen arabera murriztu daiteke.

Errepikatzeko:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
