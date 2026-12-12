### Legături unidirecționale pe rețeaua publică

Testăm perechile de legături unidirecționale între gazdele publice care se pot conecta direct: fiecare legătură este implementată independent, apoi rulează succesiv până la 5 scenarii, pentru a evita deviațiile de cache cauzate de „aceeași mașină acționând simultan ca client și server". În total, 11 legături și 48 de scenarii valide; celelalte combinații nu au fost incluse din cauza firewall-ului, NAT-ului sau a expirării conexiunilor SSH.

Criterii de testare: agregare UDP pe 4 porturi, controlul congestiei `highspeed` și `--no-gitignore`; la capătul opus rulează `msync serve --once`, iar clientul este `msync push`. `rsync` folosește `-a` și aceeași arhivă de corpus deja implementată ca și `msync`. Timpul maxim de așteptare pentru o rulare este de 30 s; expirarea este înregistrată ca „victorie prin expirare", fără a falsifica valori.

#### Prezentare generală a legăturilor

| Legătură    | Nr. scenarii | Total msync | Total rsync | Accelerare totală | Medie geometrică pe scenarii |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea     |          3 |     41,64 s |     Expirează | Victorie prin expirare |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Rapoarte de accelerare pe scenarii

`s1_xz`: aproximativ 16 MiB de fișier `.tar.xz` necomprimabil; `s2_tar`: aproximativ 18 MiB de fișier `.tar` comprimabil; `s3_small`: aproximativ 2000 de fișiere mici; `s4_inc_tail` / `s5_inc_mid`: adăugarea unui increment de 64 KiB la final / în mijlocul unei copii deja existente.

| Legătură    | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  timeout |   timeout |     timeout |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Ce arată datele

1. Rețelele cu RTT ridicat și pierderi de pachete sunt frontul principal. Legăturile intercontinentale precum c1→sea, c2→n1, c3→n1 se mențin stabil la 2.5–4.7 ori; pe direcția n1→sea, rsync a înregistrat timeout de 30 s în toate cele trei scenarii, în timp ce msync s-a completat în 13–15 s, ceea ce arată că o singură conexiune TCP devine ineficientă când BDP ridicat și pierderi aleatorii se suprapun, dar agregarea UDP pe mai multe porturi + explorarea lățimii de bandă în stil BBR încă poate avansa.
2. Pe legăturile cu RTT scăzut, câștigurile se restrâng. Creșterea de coadă/mid pe local→sea este doar 1.10–1.45 ori, iar fișierul unic necomprimat pe sea→n1: 1.16 ori. Când RTT este scăzut, pipeline-ul rsync nu este încă blocat de latență; manuirea, stabilirea legăturii și confirmarea pe bloc a msync devin costuri fixe. Nu este un gât de throughput, ci o problemă de amortizare a sarcinilor mici.
3. Scenariile de fișiere mici depind de indexul de director, nu de viteza de linie. s3_small înregistrează 1.45–3.53 ori pe 9 legături testabile, sub majoritatea fișierelor mari de pe aceeași legătură; segmentarea, rezumarea și scrierea pe disc a 2000 de fișiere ocupă o proporție semnificativă. Optimizarea ulterioară ar trebui să prioritizeze pipeline-ul de indexare/scriere, nu adăugarea de porturi.
4. Scenariile incrementale rămân constrânse de „compararea prealabilă a rezumatelor". La adăugarea a doar 64 KiB, msync trebuie încă să parcurgă întregul index; amortizat pe transferuri de fișiere mari de 3–7 s, factorul rămâne 1.6–3.1, dar timpul absolut este dominat de parcurgerea indexului.

#### Gâtu și simulare

Între două spații de nume de rețea pe un singur nod, `tc netem` injectează 100 ms RTT și pierderi aleatorii de pachete (1% pe fiecare direcție), reproducând gâtul după izolarea zgomotului de pe internetul public:

| Experiment                                   | Rezultat                                                 | Concluzie                             |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% pierdere, 10 / 16 MSS                     | 1.55 s / 1.46 s                                          | 16 MSS cu 6% mai rapid, totuși de 1.58 ori mai rapid decât rsync |
| 0% pierdere, 20 / 32 MSS                     | 1.41 s / 1.34 s                                          | Legătură curată mai rapidă, dar vezi cele două rânduri de mai jos |
| 32 MSS + negru de cale                       | PMTUD fallback 0.26 s → aprox. 3 s                       | După adăugarea ping-urilor de confirmare cu pachete mici, revine la 0.26 s |
| Peste 24 MSS + 128 KiB multi-path            | Testul hio pe patru căi a eșuat                           | Transferurile mici se înghesuiesc pe o singură cale; peste 24 MSS nu se adoptă |
| 1% pierdere, 10 / 16 / 20 MSS                | 1.64 / 1.53 / 1.50 s                                     | 16 MSS cu 7% mai rapid                |
| 5% pierdere, 10 / 16 / 20 MSS                | 1.82 / 1.68 / 1.97 s                                     | La 20 MSS apar pierderi în rafale; 16 MSS este cel mai stabil |
| 0% pierdere, rsync pe aceeași legătură       | 2.31 s                                                   | 16 MSS de 1.58 ori mai rapid         |
| 1% pierdere de pachete, rsync pe aceeași legătură                        | 2,78 s                                                   | 16 MSS, de 1,82 ori mai rapid                     |
| 1% pierdere de pachete, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps                                     | În condiții de pierdere, doar `highspeed` este utilizabil           |
| 5% pierdere de pachete, 1 / 2 / 4 porturi                      | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                | 4 porturi = optim; 1 port este deja mai lent decât rsync, la 3,64 s |
| 1% pierdere de pachete, 4 / 8 porturi                          | 1,55 s / 1,62 s                                          | 8 porturi nu aduc câștig, se menține 4 porturi             |
| 1% pierdere de pachete, FEC 0 / 1 / 2 pachete de paritate                | 1,64 s / 3,50 s / 2,50 s; date online 16,7 / 30,5 / 49,7 MB | FEC nu oferă câștig stabil; fereastra și redundanța îl încetinesc    |

Pe baza acestor rezultate s-au implementat două modificări complementare:

- `PmtudState` trimite activ un Ping mai mic decât MTU atunci când se pierd consecutiv 3 pachete mari și nu există ACK-uri recente pentru pachete mici; la primirea unui Pong, marchează calea ca „accesibilă cu pachete mici", astfel încât fallback-ul rapid pentru blackhole să nu mai depindă de traficul cu pachete mici de la nivelul aplicației. Înainte de remediere, 32 MSS prelungeau fallback-ul `mixed_traffic_blackhole` de la 0,26 s la ≈ 3 s; după remediere revine la 0,26 s, iar `general_loss` nu mai generează evaluări eronate.
- Sesiunea de sincronizare a `msync` folosește 16 MSS, iar biblioteca `mpath-core` păstrează implicit IW10, pentru a nu afecta apelurile nesincronizate. 20 MSS este mai rapid la 0% pierdere (1,41 s), dar la 5% pierdere regresează la 1,97 s; peste 24 MSS, transferul de 128 KiB se aglomerează pe o singură cale. 16 MSS este cu 6%/7%/8% mai rapid la 0/1/5% pierdere, iar cele patru căi continuă să fie utilizate echilibrat.

FEC suferă, de asemenea, un regres: la 1% pierdere, 1/2 pachete de paritate măresc datele online la 1,8/3,0 ori, dar timpul de finalizare crește, în schimb, de la 1,64 s la 3,50/2,50 s; în codul actual nu există un interval de aplicabilitate stabil, motiv pentru care nu este inclus în parametrul `--fec-parity`, pentru a evita utilizarea necorespunzătoare.

Concluzia finală: `highspeed` + 4 porturi + 16 MSS este în prezent combinația cea mai stabilă; ferestrele inițiale mai mari au avantaj doar pe legăturii curate, dar regresează în prezența pierderii de pachete sau a transferurilor mici pe mai multe căi. În această rundă s-au implementat reproductibilitatea benchmark-urilor (o singură implementare pentru matricea completă, izolarea legăturilor eșuate, persistența unor rezultate parțiale, reîncercarea prin daemonul rsync) și confirmarea PMTUD cu pachete mici; parametrul FEC nu a fost inclus.

#### Testare A/B pe legături reale

Pe legături publice, am rulat alternativ clienți cu 10 MSS și 16 MSS folosind același fișier necomprimabil de 15,13 MiB, câte 5 runde per set, cu serverul menținând aceeași versiune; am colectat valoarea `elapsed_ms` a motorului de sincronizare:

| Legătură   | Mediană 10 MSS | Mediană 16 MSS | Medie geometrică pe perechi | Runde câștigate |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Ratele de pierdere măsurate pe cele două legături au fost 9–27% și, respectiv, 5–12%, mult mai mari decât cei 1% din simulare, dar 16 MSS a fost totuși mai rapid în 4 din 5 runde, ceea ce arată că beneficiul nu este exclusiv al legăturilor curate. Fiecare set a avut o rundă cu regres, atribuită fluctuațiilor rețelei publice, fără tendință continuă.

#### Direcție pull n1→c1, testare A/B (2026-11)

Pentru a evita o abatere directională cauzată de testarea exclusivă a `push`, am efectuat o comparație de pull cu `msync pull` și daemonul `rsync` pe aceeași pereche de gazde publice. Serverul n1 deține 132 MiB de date (128 MiB necomprimabil `rand.bin` + 1000 fișiere mici de 4 KiB), iar clientul c1 golește directorul țintă și reface pull-ul în fiecare rundă; msync folosește 4 porturi UDP, rsync o singură conexiune TCP. Fiecare set a fost rulat alternativ de 3 ori, s-a luat mediana, iar cronometrajul include pornirea procesului și scrierea pe disc.

| Scenariu                   | Mediană msync | Mediană rsync |  Viteză |           Date online msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Pull complet 132 MiB           |    4846 ms |   14611 ms | 3,02x |                 138,5 MB |
| Doar 1000 fișiere mici       |     953 ms |    9381 ms | 9,84x |                   4,2 MB |
| Copie existentă, modificare 1 MiB la distanță |    1078 ms |    9860 ms | 9,15x | 1,86 MB (132,4 MB refolosite) |

Trei observații:

1. Pull-ul complet al fișierelor mari se stabilizează în jurul unei accelerări de 3 ori: cele trei runde au înregistrat 5129 / 4690 / 4846 ms pentru msync, respectiv 13325 / 14611 / 15105 ms pentru rsync, fără ca o singură rundă anormală să determine concluzia.
2. Avantajul la fișierele mici provine din stabilirea conexiunii și indexarea în masă: daemonul rsync trebuie să reenumerateze și să negocieze fiecare fișier în fiecare rundă, în timp ce msync extrage întregul director într-o singură sesiune; 953 ms se apropie deja de limita inferioară pentru parcurgerea locală a directorului și cele 1000 de operații `rename`.
3. Un increment de 1 MiB a transferat doar 1,86 MB de date online, cu `reused_bytes=132414144`, ceea ce arată că reutilizarea CDC a funcționat; deși rsync transferă și el doar blocurile modificate, trebuie totuși să efectueze verificări rulante pentru cei 128 MiB, iar cele 9,5 s au fost consumate în principal de CPU-ul local. Prima rundă, de 1574 ms, a fost mai lungă decât cele două runde ulterioare (1078 / 1048 ms), din cauza costului reconstruirii inițiale a indexului de blocuri; în regim staționar ar trebui luate în considerare ultimele două runde.

#### Reproducere

```bash
# Matrice directională multi-gazdă (o singură implementare, legăturile eșuate sunt omise, iar rezultatele parțiale sunt păstrate)
bun msync/bench/run_matrix.js

# Simulare netns standalone: RTT de 100 ms, 1% pierdere de pachete, 4 porturi
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Puncte nefinalizate: `s5_inc_mid` de la c1→n1 și `s2`–`s5` de la sea→n1 nu s-au finalizat din cauza expirării timpului de așteptare SSH la capătul opus; rsync de la n1→sea a atins limita inferioară de 30 s. Aceste lacune nu afectează concluzia că „msync nu este mai lent decât rsync în niciunul dintre scenariile măsurabile".
