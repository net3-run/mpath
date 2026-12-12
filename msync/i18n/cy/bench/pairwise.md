### Cysylltiadau cyfeiriadol rhwydwaith cyhoeddus

Rhwng hostiau cyhoeddus y gellir cysylltu'n uniongyrchol, cynhaliwch fesuriadau parau cyfeiriadol ar bob cysylltiad: gosodwch bob cysylltiad ar wahân unwaith, ac yna rhedwch hyd at 5 senario ar y drefn honno i osgoi gwyriad storio cais lle mae "yr un beiriant yn gweithredu fel cleient a gweinydd ar yr un pryd". Cyfanswm o 11 cysylltiad a 48 senario dilys; ni gynnwysir y cyfuniadau arall oherwydd ffrwdiau tân, NAT neu amseroedd aros SSH.

Manylion y prawf: uno UDP ar 4 phort, rheolaeth orlwytho `highspeed`, a `--no-gitignore`; y pen gwrthwyneb yn defnyddio `msync serve --once`, a'r cleient yn defnyddio `msync push`. Defnyddir `-a` gan `rsync`, yr un fath â `msync` yn defnyddio'r un goeden deunydd sydd eisoes wedi'i gosod. Terfyn amser ar gyfer un prawf: 30 s; os myna hi heibio'r amser, cofnodir fel "ennill oherwydd amseroedd aros", heb ffugio gwerthoedd.

#### Trosolwg o'r cysylltiadau

| Cysylltiad | Nifer y senarios | Cyfanswm msync | Cyfanswm rsync | Cyflymiad cyfanswm | Cymedr geometrig fesul senario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       amseroedd aros | Ennill oherwydd amseroedd aros |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Cymharebau cyflymiad fesul senario

`s1_xz`: tua 16 MiB o `.tar.xz` anghywasgadwy; `s2_tar`: tua 18 MiB o `.tar` y gellir ei gywasgu; `s3_small`: tua 2000 o ffeiliau bach; `s4_inc_tail` / `s5_inc_mid`: ychwanegu 64 KiB at y pen / canol ar ben copi sydd eisoes.

| Cysylltiad | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  amseroedd aros |   amseroedd aros |     amseroedd aros |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Beth mae'r data yn ei ddangos

1. Cysylltiadau â RTT uchel a cholled paciau yw'r prif faes brwydr. Mae cysylltiadau traws-gyfandir fel c1→sea, c2→n1 a c3→n1 yn sefydlog ar 2.5–4.7 gwaith; ar gyfeiriad n1→sea, mynychodd bob un o dri senario rsync amseroedd aros 30 s, tra bod msync yn dal i gwblhau o fewn 13–15 s. Mae hyn yn dangos bod un cysylltiad TCP eisoes wedi methu pan fydd BDP uchel yn cyd-fynd â cholled paciau ar hap, ond bod uno UDP aml-bort a phrofi band eang ar batrwm BBR yn dal i allu symud ymlaen.
2. Mae buddion ar gysylltiadau RTT isel yn lleihau. Ar gyfer ychwanegiadau pen / canol ar local→sea, dim ond 1.10–1.45 gwaith yw'r cyflymiad, ac ar sea→n1, dim ond 1.16 gwaith ar gyfer un ffeil anghywasgadwy. Pan fo RTT yn isel, nid yw llifwaith rsync wedi'i rwystro gan RTT eto, ac mae cysylltu, sefydlu cysylltiad a chadarnhau pob bloc gan msync yn gost sefydlog; nid diffyg band eang yw hwn, ond problem amortio ar gyfer tasgau bach.
3. Mae senario ffeiliau bach yn dibynnu ar fynegai'r cyfeiriadell yn hytrach na chyflymder y llinell. Ar 9 cysylltiad y gellir eu mesur, mae s3_small yn 1.45–3.53 gwaith, yn is na'r rhan fwyaf o ffeiliau mawr ar yr un cysylltiadau; mae rhannu, crynodebu a sgrinio 2000 o ffeiliau un ar un yn cymryd cyfran sylweddol. Os yw'n cael ei optimeiddio ymhellach, rhoddywch flaenoriaeth i lifwaith y mynegai a'r sgrinio, yn hytrach na churio mwy o borthau.
4. Mae senario ychwanegiadau yn dal i gael ei gyfyngu gan y "cymharu crynodeb yn gyntaf". Pan fo dim ond 64 KiB yn cael ei ychwanegu, mae msync yn dal i fod angen sganio'r mynegai cyfan; ar ôl amortio dros drosglwyddiadau ffeiliau mawr o 3–7 eiliad, mae'n dal i gyflwyno 1.6–3.1 gwaith, ond mae'r amser absoliwt eisoes wedi'i ddominio gan dreigl y mynegai.

#### Cyfyngiadau ac efelychiad

Rhwng dau enwadur rhwydwaith ar yr un beiriant, defnyddiwch `tc netem` i ychwanegu RTT o 100 ms a cholled paciau ar hap (1% ym mhob cyfeiriad), gan wahanu sŵn y rhwydwaith cyhoeddus i ail-greu'r cyfyngiad:

| Arbrof                                       | Canlyniad                                                | Casgliad                              |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% colled pecynnau, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS yn 6% yn gyflymach, ond yn dal 1.58 gwaith yn gyflymach na rsync    |
| 0% colled pecynnau, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Mae llwybr glân yn gyflymach, ond gweler y ddau olwg isod            |
| 32 MSS + twll du llwybr                            | Cwmpio PMTUD 0.26 s → tua 3 s                               | Ar ôl ychwanegu ping cadarnhau pecynnau bach, yn dychwelyd i 0.26 s     |
| 24 MSS neu fwy + llwybrau lluosog 128 KiB                 | Methiant prawf pedair llwybr hio                                       | Mae trosglwyddiadau bach yn cael eu gwasgu ar un llwybr; dim defnydd o 24 MSS neu fwy |
| 1% colled pecynnau, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS yn 7% yn gyflymach                          |
| 5% colled pecynnau, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | Colled pecynnau sydyn ar 20 MSS; 16 MSS yn y sefydlogaf      |
| 0% colled pecynnau, yr un llwybr â rsync                        | 2.31 s                                                   | 16 MSS yn 1.58 gwaith yn gyflymach                     |
| 1% colled pecynnau, rsync ar yr un cyswllt | 2.78 s | 16 MSS yn 1.82 gwaith yn gyflymach |
| 1% colled pecynnau, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps | Dim ond `highspeed` sy'n ddefnyddiadwy o dan golled pecynnau |
| 5% colled pecynnau, 1 / 2 / 4 porth | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s) | 4 porth yn orau; mae 1 porth eisoes yn arafach na rsync 3.64 s |
| 1% colled pecynnau, 4 / 8 porth | 1.55 s / 1.62 s | Dim budd o 8 porth, cadw 4 porth |
| 1% colled pecynnau, FEC 0 / 1 / 2 pecyn cydraddoldeb | 1.64 s / 3.50 s / 2.50 s; beitiau ar-lein 16.7 / 30.5 / 49.7 MB | Dim budd sefydlog o FEC, yn cael ei arafu gan ffenestr a chyfrwyseb |

Ar sail hyn, gweithredwyd dau newid cysylltiedig:

- Pan fydd `PmtudState` yn colli 3 phecyn mawr yn olynol heb ACK pecyn bach diweddar, mae'n anfon Ping sy'n llai na'r MTU yn rhagweithiol; ar ôl derbyn Pong, mae'n nodi'r llwybr fel “pecyn bach yn cyrraedd”, gan alluogi'r twll du i gilio'n gyflym heb ddibynnu mwyach ar draffig pecynnau bach o'r haen gymhwysiad. Cyn y cywiriad, roedd 32 MSS yn llusgo cilio `mixed_traffic_blackhole` o 0.26 s i oddeutu 3 s; ar ôl y cywiriad mae'n dychwelyd i 0.26 s, ac ni fydd `general_loss` yn camfarnu chwaith.
- Mae sesiwn gydamseru `msync` yn defnyddio 16 MSS, tra bod llyfrgell `mpath-core` yn dal i gadw IW10 yn ddiofyn i osgoi effeithio ar alwyr anghydamserol. Mae 20 MSS yn gyflymach ar 0% colled pecynnau (1.41 s), ond mae'n dirywio i 1.97 s ar 5% colled pecynnau; mae 24 MSS a mwy yn gwneud i drosglwyddiad 128 KiB gael ei wasgu i un llwybr. Mae 16 MSS yn 6%/7%/8% yn gyflymach ar 0/1/5% colled pecynnau yn ôl y drefn, ac mae'r pedwar llwybr yn dal i gael eu defnyddio'n gyfartal.

Mae FEC hefyd wedi'i gilio: ar 1% colled pecynnau mae 1/2 pecyn cydraddoldeb yn chwyddo beitiau ar-lein i 1.8/3.0 gwaith, tra bod yr amser cwblhau yn lle hynny yn newid o 1.64 s i 3.50/2.50 s; yn y cod presennol nid oes ystod gymwysadwy sefydlog, felly nid yw'n cael ei chynnwys yn y paramedr `--fec-parity`, rhag ofn ei gamddefnyddio.

Casgliad terfynol: `highspeed` + 4 porth + 16 MSS yw'r cyfuniad mwyaf sefydlog ar hyn o bryd; dim ond ar gysylltiadau glân y mae ffenestr gychwynnol fwy yn well, ac mae'n dirywio pan fydd colled pecynnau neu drosglwyddiadau bach aml-lwybr. Yn y rownd hon gweithredwyd atgynhyrchedd meincnod (defnyddio unwaith i redeg y matrics cyfan, ynysu methiannau fesul cyswllt, parhau canlyniadau rhannol, ailgeisio ar y daemon rsync) a chadarnhad pecynnau bach PMTUD; ni chynhwyswyd paramedr FEC.

#### Cyswllt go iawn A/B

Ar gyswllt cyhoeddus, gyda'r un ffeil 15.13 MiB anghywasgedol, rhedeg cleientiaid 10 MSS a 16 MSS bob yn ail, 5 rownd y grŵp, gyda'r gweinydd yn cadw'r un fersiwn, a chymryd `elapsed_ms` yr injan gydamseru:

| Cyswllt | Canolrif 10 MSS | Canolrif 16 MSS | Cymedr geometrig paru | Buddugoliaethau |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Roedd cyfraddau colled pecynnau mesuredig y ddau gyswllt yn 9–27% a 5–12% yn y drefn honno, lawer yn uwch na'r 1% a efelychwyd, ond roedd 16 MSS yn dal yn gyflymach mewn 4/5 rownd, sy'n dangos nad yw'r budd yn gyfyngedig i gysylltiadau glân. Roedd un rownd o gilio ym mhob grŵp, sy'n perthyn i aflonyddwch y rhwydwaith cyhoeddus, heb dueddiad cyson.

#### Cyfeiriad tynnu n1→c1 A/B (2026-11)

Er mwyn osgoi tuedd cyfeiriad o brofi `push` yn unig, defnyddiwyd `msync pull` a daemon `rsync` i wneud cymhariaeth tynnu ar yr un pâr o westeiwyr cyhoeddus. Mae gweinydd n1 yn dal corpus 132 MiB (128 MiB `rand.bin` anghywasgedol + 1000 o ffeiliau bach 4 KiB), ac mae cleient c1 yn clirio'r cyfeiriadur targed bob rownd cyn tynnu eto; mae msync yn mynd trwy 4 porth UDP, tra bod rsync yn mynd trwy un TCP. Rhedwyd 3 rownd bob yn ail fesul grŵp, gan gymryd y canolrif; mae'r amseru yn cynnwys cychwyn y broses ac ysgrifennu i'r ddisg.

| Sefyllfa | Canolrif msync | Canolrif rsync | Cyflymu | Beitiau ar-lein msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Llawn 132 MiB | 4846 ms | 14611 ms | 3.02x | 138.5 MB |
| Dim ond 1000 o ffeiliau bach | 953 ms | 9381 ms | 9.84x | 4.2 MB |
| Copi eisoes yn bodoli, 1 MiB wedi newid o bell | 1078 ms | 9860 ms | 9.15x | 1.86 MB (ailddefnyddio 132.4 MB) |

Tri arsylwad:

1. Mae tynnu llawn ffeiliau mawr yn sefydlog ar oddeutu 3 gwaith; y tair rownd oedd 5129 / 4690 / 4846 ms, a rsync oedd 13325 / 14611 / 15105 ms, heb unrhyw werth annormal un rownd yn dominyddu'r casgliad.
2. Mae mantais ffeiliau bach yn dod o sefydlu cyswllt a mynegeio swp: mae daemon rsync yn ailrestru ac yn trafod fesul ffeil bob rownd, tra bod msync yn tynnu'r goeden gyfan mewn un sesiwn; mae 953 ms eisoes yn agos at isafswm taith cyfeiriadur lleol a 1000 o `rename`.
3. Dim ond 1.86 MB o feitiau ar-lein a drosglwyddwyd ar gyfer y cynnydd 1 MiB, `reused_bytes=132414144`, sy'n dangos bod ailddefnydd CDC yn gweithio; er bod rsync hefyd yn trosglwyddo blociau gwahaniaeth yn unig, mae'n dal angen gwneud gwirio rholio dros 128 MiB, ac mae'r 9.5 s yn cael ei wario'n bennaf ar CPU lleol. Mae'r rownd gyntaf o 1574 ms yn uwch na'r ddwy rownd ddiwethaf o 1078 / 1048 ms, sef cost ailadeiladu'r mynegai bloc gyntaf; dylid edrych ar y ddwy rownd olaf ar gyfer y cyflwr sefydlog.

#### Atgynhyrchu

```bash
# Matrics cyfeiriadol aml-westeiwr (defnyddio unwaith, cysylltiadau sy'n methu yn cael eu hepgor a chanlyniadau rhannol yn cael eu cadw)
bun msync/bench/run_matrix.js

# Efelychiad netns ar un gyfrifiadur: 100 ms RTT, 1% colli pecynnau, 4 phort
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Eitemau anorffenedig: `s5_inc_mid` o c1→n1 a `s2`–`s5` o sea→n1 heb orffen oherwydd amsergor SSH y pen arall; mae rsync o n1→sea ar derfyn isaf amsergor o 30 s. Nid yw'r bylchau uchod yn effeithio ar y casgliad bod "msync, ym mhob senario mesuradwy, nid yn arafach na rsync".
