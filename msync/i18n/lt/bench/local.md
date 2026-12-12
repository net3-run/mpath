### Vietinis kilpinis ryšys

Kilpiniame kanale nėra tinklo delsos ir paketų praradimo, todėl jis naudojamas stebėti protokolo, maišos funkcijos ir disko sąnaudas. Testavimo mašina – Apple M2 Max (12 branduolių, 64 GiB), macOS 27.0.1; `msync` veikia keturių uostų UDP kilpiniu režimu per `serve` ir `sync`, o `rsync 3.5.2` atlieka vietinio katalogo kopijavimą. Kiekviena grupė paleidžiama pakaitomis 5 kartus ir imama mediana; prieš ir po perdavimo atliekamas visiškas SHA-256 patikrinimas, o derinimo žurnalai išjungiami.

`rsync` inkrementiniam sinchronizavimui naudojami parametrai `--no-whole-file --modify-window=-1`, kad pagal numatytąjį sekundžių tikslumo modifikavimo laiką nebūtų praleisti mažesnių nei sekundė pakeitimai; `rsync` naudoja `--delete`, o `msync` – `--no-gitignore`, kad katalogų struktūra būtų suderinta su `rsync`.

Visiškas sinchronizavimas:

| Sąlyga           | Failų sk. |   Duomenų kiekis |   msync | rsync -a | Laiko santykis |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Vieno failo mišrus krūvis |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Maži failai         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Šaltinio kodų saugykla       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate šaltinis       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Maksimali atmintis:

| Sąlyga           |   msync |   rsync |
| :------------- | ------: | ------: |
| Vieno failo mišrus krūvis | 568 MiB | 9.2 MiB |
| Maži failai         |  26 MiB | 9.3 MiB |
| Šaltinio kodų saugykla       |  74 MiB |  10 MiB |
| crate šaltinis       |  85 MiB |  23 MiB |

Inkrementinis sinchronizavimas, pakeitus didžiausio failo 4 KiB; vieno failo atveju papildomai pakeista 1 MiB:

| Sąlyga           |        Pakeitimų kiekis |   msync | rsync -a | Laiko santykis |
| :------------- | ------------: | ------: | -------: | -----: |
| Vieno failo mišrus krūvis | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Šaltinio kodų saugykla       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate šaltinis       |         4 KiB |   72 ms |   199 ms |  2.76x |

Vieno failo visiško sinchronizavimo atveju stabiliosios būsenos `msync` perdavimo sparta siekia apie 539 MiB, o `rsync` perduoda pradinį 1153 MiB kiekį. Suspaudžiamas tekstas naudojant zstd gerokai sumažėja, o nesuspaudžiami atsitiktiniai duomenų segmentai išlieka beveik tokio pat dydžio. Inkrementiniame režime `msync` perduoda tik 24–62 KiB dydžio blokų santraukas ir pakeistus blokus, o likusius blokus panaudoja iš vietinio seno failo.

Kilpiniame kanale pralaidumas pakankamas, o delsa beveik lygi nuliui, todėl vietinis `rsync` inkrementinis atkūrimas jau yra pakankamai greitas; dėl to vieno failo inkrementiniame režime `msync` veikia lėčiau už `rsync`. Viešajame tinkle inkrementinio sinchronizavimo ribojamasis veiksnys yra kelionės pirmyn ir atgal delsa, o ne vietinis diskas; tokiu atveju `msync` perdavimas blokais ir vietinių failų dalių pakartotinis naudojimas yra pranašesni – žr. ankstesnį skyrių su realiais viešojo tinklo duomenimis.

Maksimali `msync` atminties sąnauga didesnė nei `rsync` ir daugiausia lemia `hio` priėmimo puslapių baseinas bei `mpath` kelyje esančių duomenų langas. Šiuo metu atmintis rezervuojama pagal maksimalią reikšmę, tačiau vėliau ją galima sumažinti pagal kelio MTU ir kelyje esančių baitų kiekį.

Pakartojimas:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
