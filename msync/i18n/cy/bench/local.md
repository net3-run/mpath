### Cylchdroi lleol

Nid oes oedi rhwydwaith na cholli pecynnau ar y llinell gylchdroi, felly defnyddir hi i arsylwi ar faterion protocol, hashio a chost ddisg. Y peiriant prawf yw Apple M2 Max (12 craidd, 64 GiB), macOS 27.0.1; rhedir `msync` ar gylchdroi UDP pedwar porth drwy `serve` a `sync`, ac mae `rsync 3.5.2` yn copïo cyfeiriadur lleol. Rhedir pob grŵp 5 gwaith yn gyfystyr a chymryd y canolrif; cyn a phob trosglwyddiad, gwiriwch SHA-256 llawn, a thorrwch logiau dadfygio.

Mewn gwaith uwchdodiadol, defnyddir gan `rsync` y dewisiadau `--no-whole-file --modify-window=-1` i osgoi methu canfod newidiadau is-eiliad oherwydd amser newid eiliadol; defnyddir `--delete` gan `rsync`, a defnyddir `--no-gitignore` gan `msync` i gyfateb i gyfeiriadur llawn `rsync`.

Tunio llawn:

| Senario           | Nifer ffeiliau |   Cyfaint data |   msync | rsync -a | Cymhareb amser |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Lwyth cymysg un ffeil |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Ffeiliau bach   |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Gwaretau cod    |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Ffynhonnell crate |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Safon uchaf cof:

| Senario           |   msync |   rsync |
| :------------- | ------: | ------: |
| Lwyth cymysg un ffeil | 568 MiB | 9.2 MiB |
| Ffeiliau bach     |  26 MiB | 9.3 MiB |
| Gwaretau cod      |  74 MiB |  10 MiB |
| Ffynhonnell crate |  85 MiB |  23 MiB |

Uwchdodiad: newid 4 KiB yn y ffeil fwyaf; ym mhrawf un ffeil, newid 1 MiB ychwanegol:

| Senario           |        Cyfaint newid |   msync | rsync -a | Cymhareb amser |
| :------------- | ------------: | ------: | -------: | -----: |
| Lwyth cymysg un ffeil | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Gwaretau cod    |         4 KiB |   78 ms |   129 ms |  1.65x |
| Ffynhonnell crate |         4 KiB |   72 ms |   199 ms |  2.76x |

Ym mhrawf tunio llawn un ffeil, cyfaint trosglwyddo sefydlog `msync` yw tua 539 MiB, tra bod `rsync` yn trosglwyddo'r 1153 MiB gwreiddiol; ar ôl cywasgu testun adnoddadwy â zstd, mae ei faint yn gostwng yn sylweddol, tra bod darnau ar hap anghywasgadwy yn aros yn fras yr un faint. Ym mhrawf uwchdodiadol, dim ond crynodebau blociau a blociau newid o 24 i 62 KiB y mae `msync` yn eu trosglwyddo; mae'r gweddill o'r blociau'n cael eu hailddefnyddio o'r hen ffeil leol.

Gan fod band eang y cylchdroi'n ddigonol ac yr oedi bron yn sero, mae ail-lunio uwchdodiad lleol `rsync` eisoes yn ddigon cyflym; felly, mae `msync` yn arafach na `rsync` wrth uwchdodi un ffeil. Ar gysylltiadau rhwydwaith cyhoeddus, y cyfyngiad uwchdodiadol yw'r amser mynd a dod, nid y disg lleol; ar y sefyllfa honna, mae trosglwyddo bloc ar ôl bloc a hailddefnyddio lleol `msync` yn fwy buddiol, fel y dangosir gan ddata gwirioneddol rhwydwaith cyhoeddus yn yr adran flaenorol.

Mae safon uchaf cof `msync` yn uwch na `rsync`, yn bennaf oherwydd cronfa dudalennau derbyn `hio` a'r ffenestr ar y ffordd `mpath`. Ar hyn o bryd, cadwir yn ôl y safon uchaf; yn ddiweddarach, gellir ei chryfhau yn ôl MTU'r llwybr a'r nifer o feidiau ar y ffordd.

Ail-greu:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
