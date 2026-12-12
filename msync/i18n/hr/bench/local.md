### Lokalna petlja

Petljana veza nema mrežnog kašnjenja niti gubitka paketa, pa se koristi za praćenje protokola, hashiranja i opterećenja diska. Testni računalni je Apple M2 Max (12 jezgre, 64 GiB), macOS 27.0.1; `msync` se pokreće preko petlje na četiri UDP porta pomoću `serve` i `sync`, dok `rsync 3.5.2` obavlja kopiranje lokalnog direktorija. Svaka skupina pokreće se naizmjenično 5 puta i uzima se medijana; prije i nakon prijenosa provjerava se cjelokupni SHA-256, a dnevnik za otklanjanje grešaka isključen je.

Za inkrementalnu sinhronizaciju `rsync` koristi `--no-whole-file --modify-window=-1` kako bi se izbjeglo da uobičajeno praćenje izmjena u sekundama propusti prepravke u milisekundama; `rsync` koristi `--delete`, dok `msync` koristi `--no-gitignore` da bi se uskladio s `rsync`-om po pitanju potpunog direktorija.

Cjelovita sinhronizacija:

| Scenario           | Broj datoteka |   Količina podataka |   msync | rsync -a | Omjer vremena |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Mješovito opterećenje jedne datoteke |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Male datoteke         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Repozitorij izvornog koda       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Izvor cratea       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Vrhunsko korištenje memorije:

| Scenario           |   msync |   rsync |
| :------------- | ------: | ------: |
| Mješovito opterećenje jedne datoteke | 568 MiB | 9.2 MiB |
| Male datoteke         |  26 MiB | 9.3 MiB |
| Repozitorij izvornog koda       |  74 MiB |  10 MiB |
| Izvor cratea       |  85 MiB |  23 MiB |

Inkrementalna sinhronizacija, uz izmjenu 4 KiB u najvećoj datoteci, a u scenariju s jednom datotekom dodatno izmjenu 1 MiB:

| Scenario           |        Količina izmjena |   msync | rsync -a | Omjer vremena |
| :------------- | ------------: | ------: | -------: | -----: |
| Mješovito opterećenje jedne datoteke | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Repozitorij izvornog koda       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Izvor cratea       |         4 KiB |   72 ms |   199 ms |  2.76x |

U scenariju s jednom datotekom i cjelovitom sinhronizacijom, `msync` u stabilnom stanju prenosi približno 539 MiB, dok `rsync` prenosi izvornih 1153 MiB; komprimibilan tekst znatno se smanjuje nakon zstd kompresije, dok se nekompribibilni nasumični dijelovi uglavnom zadržavaju u izvornoj veličini. U inkrementalnom scenariju `msync` prenosi samo sažetke blokova i izmijenjene blokove veličine od 24 do 62 KiB, dok se ostali blokovi ponovno koriste iz lokalnih starih datoteka.

Petljana veza ima dovoljno propusnog opsega, a kašnjenje je blizu nule, pa je lokalna inkrementalna rekonstrukcija `rsync`-a već dovoljno brza, tako da je `msync` u inkrementalnom scenariju s jednom datotekom sporiji od `rsync`-a. Kod inkrementalne sinhronizacije preko javne mreže usko grlo je povratno kašnjenje, a ne lokalni disk; tada prednost ima `msync`-ov prijenos po blokovima i ponovna upotreba lokalnih podataka, što pokazuju podaci iz stvarne javne mreže iz prethodnog odjeljka.

Vrhunsko korištenje memorije `msync`-a veće je od `rsync`-a, uglavnom zbog prihvatnog bazena stranica u `hio`-u i prozora podataka u prijenosu u `mpath`-u. Trenutno se memorija rezervira prema vršnoj vrijednosti, a kasnije se može smanjiti u skladu s MTU-om putanje i brojem bajtova u prijenosu.

Ponavljanje:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
