### Naisc dhíreacha phoiblí

Déantar tástáil péire dhíreach ar naisc dhíreacha idir óstáin phoiblí inár nolt: cuirtear gach nasc i bhfeidhm ar leithligh, ansin ritear suas le 5 scéal i gceann a chéile, chun claonadh taisce a sheachaint nuair a bhíonn "an mheaisín chéanna ag feidhmiú mar chliaint agus mar fhreastalaí" ag an am céanna. Tá 11 nasc agus 48 scéal bailí i gceist; níor áiríodh na comhcheangail eile de bharr fireall, NAT nó teirmeacha SSH.

Modh tástála: comhtháthú UDP 4 phort, rialú sáithrithe `highspeed`, `--no-gitignore`; is é `msync serve --once` an taobh eile, agus is é `msync push` an cliant. Úsáideann `rsync` an rogha `-a`, agus úsáideann sé an crann ábhair chéanna atá curtha i bhfeidhm le `msync`. Is é 30 s an uasteorainn teirmeach do gach iarracht; má théann sé thar an teorainn, meastar "bua trí theirmeach" é, agus ní dhéantar luachanna a shamhlú.

#### Forbhreathnú ar na naisc

| Nasc      | Líon scéal | Iomlán msync | Iomlán rsync | Treisithiú iomlán | Meán geoiméadrach scéal ar scéal |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Teirmeach | Bua trí theirmeach |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Cóimheasa treisithiúcháin de réir scéil

`s1_xz`: thart ar 16 MiB de `.tar.xz` nach féidir a chomhbhrú; `s2_tar`: thart ar 18 MiB de `.tar` is féidir a chomhbhrú; `s3_small`: thart ar 2000 comhad beag; `s4_inc_tail` / `s5_inc_mid`: breiseán 64 KiB ag an deireadh / i lár an ábhair atá ann cheana.

| Nasc      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Teirmeach |   Teirmeach |     Teirmeach |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Cad a léiríonn na sonraí?

1. Is iad naisc le RTT ard agus caillteanais páicéad an phríomhthalamh catha. Ar naisc tras-mhórthíracha amhail c1→sea, c2→n1 agus c3→n1, fanann an treisithiú idir 2.5–4.7 huaire; ar an treo n1→sea, chuaigh gach ceann de na trí scéal rsync thar an teorainn 30 s, ach chríochnaigh msync fós laistigh de 13–15 s. Léiríonn sé seo go bhfuil TCP aonair éagobhsaí nuair a chomhcheanglaítear BDP ard le caillteanais páicéad randamacha, ach go bhféadfadh comhtháthú UDP ilphort agus braite leathanaigh stíle BBR an t-ardán a choinneáil ag gluaiseacht.
2. Ar naisc le RTT íseal, laghdaítear an tairbhe. Ar local→sea, ní bhíonn an treisithiú do bhreiseáin ag an deireadh / i lár an ábhair ach 1.10–1.45 huaire; ar sea→n1, ní bhíonn an treisithiú do chomhad aonair nach féidir a chomhbhrú ach 1.16 huaire. Nuair atá an RTT íseal, ní bhíonn sreabhán rsync sáinnithe ag an RTT fós, agus fásann lámhach, bunú naisc agus deimhniú gach bloic i msync ina gcostas seasta; ní easnamh leathanaigh é seo, ach fadhb le costais a mhaolú ar thascanna beaga.
3. Ar scéalanna comhad beag, braitheann an toradh ar innéacs an fholacháin seachas ar luas líne. Ar 9 nasc inbhraite, bhí s3_small idir 1.45–3.53 huaire, níos ísle ná ar fhormhór na gcomhad móra ar an nasc céanna; thóg roinnt na 2000 comhad, ríomh na n-achomair agus scríobh gach comhad ar an diosca cuid mhór den am. Chun feabhas a chur air tuilleadh, ba cheart tosú le sreabhán an innéacs agus an scríbhneoireachta ar an diosca, seachas níos mó port a chur leis.
4. Ar scéalanna breiseáin, fós féin tá srian ag "comparáid na n-achomair ar dtús". Nuair nach ndéantar ach 64 KiB a chur leis, caithfidh msync an t-innéacs iomlán a scanadh fós; tar éis é a mhaolú thar tharchur comhad mór 3–7 soicind, fós féin tá an treisithiú idir 1.6–3.1 huaire, ach is é dul trín innéacs is mó a rialaíonn an t-am iomlán.

#### Sriananna agus insamhlú

Idir dhá spás ainmniúcháin líonra ar an mbealach céanna, cuireadh 100 ms RTT agus caillteanais páicéad randamacha (1% i ngach treo) isteach le `tc netem`. Tar éis torann an phobail a sheachaint, athchruthaíodh an srian:

| Turgnamh                                         | Toradh                                                     | Conclúid                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% caillteanais, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | Tá 16 MSS 6% níos tapúla, agus fós 1.58 huaire níos tapúla ná rsync    |
| 0% caillteanais, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Níos tapúla ar líonra glan, féach an dá thurgnamh thíos            |
| 32 MSS + poll dubh ar an mbealach                            | D'fhill PMTUD ar 0.26 s → thart ar 3 s                               | Tar éis ping deimhnithe do pháicéid bheaga a chur leis, d'fhill sé ar 0.26 s     |
| 24 MSS nó níos mó + 128 KiB ar ilbhealaí                 | Theip ar thurgnamh ceithre bhealaí hio                                       | Braitheann an tarchur beag ar bhealach amháin; ní úsáidtear 24 MSS nó níos mó |
| 1% caillteanais, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | Tá 16 MSS 7% níos tapúla                          |
| 5% caillteanais, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | Tagann caillteanais páicéad tobann chun cinn ag 20 MSS; is é 16 MSS an ceann is cobhsaí      |
| 0% caillteanais, rsync ar an nasc céanna                        | 2.31 s                                                   | Tá 16 MSS 1.58 huaire níos tapúla                     |
| 1% caillteanas páicéad, rsync ar an nasc céanna                        | 2.78 s                                                   | 16 MSS, 1.82 huaire níos tapúla                     |
| 1% caillteanas páicéad, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | faoi chailleadh páicéad, ní bhíonn ach `highspeed` in úsáid           |
| 5% caillteanas páicéad, 1 / 2 / 4 phort                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | is é 4 phort an ceann is fearr; tá 1 phort níos moille ná rsync ag 3.64 s |
| 1% caillteanas páicéad, 4 / 8 phort                          | 1.55 s / 1.62 s                                          | gan buntáiste ag 8 phort; coinnítear 4 phort             |
| 1% caillteanas páicéad, páirceanna paráide FEC 0 / 1 / 2                | 1.64 s / 3.50 s / 2.50 s; baithe ar líne 16.7 / 30.5 / 49.7 MB | gan buntáiste cobhsaí ó FEC; meadaíonn sliotán agus iomarcaíocht é níos moille    |

De réir sin, rinneadh dhá leasú comhfhreagracha:

- `PmtudState`, nuair a chailleann 3 mhórphacáiste as a chéile gan ACK le déanaí do phacáistí beaga, seolann sé Ping níos lú ná MTU; nuair a fhaigheann sé Pong, marcáiltear an bealach mar "pacáistí beaga inrochtaine" chun go gfillfidh an gaothphróim go tapa gan brath a thuilleadh ar thrácht pacáistí beaga ag leibhéal an fheidhmchláir. Sula ndearnadh an ceartúchán, chuir 32 MSS an filleadh ó `mixed_traffic_blackhole` ó 0.26 s go thart ar 3 s; tar éis an cheartúcháin, ar ais ag 0.26 s, agus ní dhéanfaidh `general_loss` breathnú mícheart ach oiread.
- Glactar le 16 MSS do shéisiúin sioncronaithe `msync`, agus coinníonn an leabharlann `mpath-core` IW10 mar rogha réamhshocraithe, chun gan cur isteach ar na chuirteach neamh-shioncronaithe. Tá 20 MSS níos tapúla faoi 0% caillteanas páicéad (1.41 s), ach meathann sé go 1.97 s faoi 5% caillteanas; 24 MSS nó níos mó cheadaíonn do thrasnú 128 KiB ciorlú ar bhealach amháin. Tá 16 MSS 6%/7%/8% níos tapúla faoi 0/1/5% caillteanas páicéad, agus úsáidtear na ceithre bhealach go cothrom fós.

Rinneadh an filleadh céanna ar FEC: faoi 1% caillteanas páicéad, méadaíonn 1/2 pháirc pharáide na baithe ar líne go 1.8/3.0 huaire, ach fad an chríochnaithe a dhéanann é 3.50/2.50 s in ionad 1.64 s; níl aon raon feidhme cobhsaí ann sa chód reatha, mar sin ní chuirtear isteach é mar pharaiméadar `--fec-parity`, chun mí-úsáid a sheachaint.

An tátal deiridh: is é `highspeed` + 4 phort + 16 MSS an teaglaim is cobhsaí faoi láthair; níl buntáiste ag sliotán tosaigh níos mó ach ar naisc ghlana, agus meathann sé nuair a bhíonn caillteanas páicéad nó trasnú beag ilbhealaigh ann. Sa bhabhta seo, cuireadh infhillteacht an bhunlíne i bhfeidhm (cur i bhfeidhm amháin chun an maitrís iomlán a rith, aonair gach naisc a theipeadh, cuid de na torthaí a choinneáil go buan, agus athdhéanamh ar fhreastalaí rsync), chomh maith le deimhniú pacáistí beaga PMTUD; níor cuireadh paraiméadar FEC isteach.

#### A/B ar naisc fhíor

Ar naisc phoiblí, ríomhtar an cliant 10 MSS agus 16 MSS go malartach leis an gcomhad neamh-chomhbhrúite 15.13 MiB céanna, 5 babhta gach grúpa, an freastalaí ar an leagan céanna; glactar le `elapsed_ms` an inneall sioncronaithe:

| Nasc   | Meán 10 MSS | Meán 16 MSS | Meán geoiméadrach péire | Uaillimh |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Ba iad 9–27% agus 5–12% rátaí fíor-chailleadh páicéad an dá nasc, i bhfad níos airde ná 1% san insamhlúchán; mar sin féin, bhí 16 MSS níos tapúla i 4/5 babhta, rud a léiríonn nach baintear an buntáiste amach ar naisc ghlana amháin. Bhí filleadh amháin i ngach grúpa, de bharr athrúcháin ar an ngréasán poiblí, agus gan treocht leanúnach.

#### A/B i dtreo tarraing n1→c1 (2026-11)

Chun claonadh treo a sheachaint nach ndéanfadh an tástáil ach `push` a thástáil, rinneadh comparáid tarraing freisin le `msync pull` agus freastalaí `rsync` ar an gcóip chéanna de chomhairle poiblí. Bhí 132 MiB ábhair ag an bhfreastalaí n1 (128 MiB `rand.bin` neamh-chomhbhrúite + 1000 comhad beag 4 KiB); gach babhta, bhris an cliant c1 an fillteán sprioc agus tharraing arís; d'úsáid `msync` 4 phort UDP, agus d'úsáid `rsync` aon bhealach TCP amháin. Ríomhtar 3 babhta gach grúpa go malartach, glactar leis an meán, agus cuimsíonn an t-am tosú an phróisis agus scríobh ar an diosca.

| Cás                   | Meán msync | Meán rsync |  Tapaíocht |           Baithe ar líne msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Tarraing iomlán 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| 1000 comhad beag amháin       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Cóip ann cheana, 1 MiB athraithe ag an bhfreastalaí |    1078 ms |    9860 ms | 9.15x | 1.86 MB (132.4 MB athúsáidte) |

Trí bhreathnóireacht:

1. Ar tharraingt iomlán an chomhad mhóir, bhí an toradh cobhsaí ag thart ar 3 huaire; ba iad 5129 / 4690 / 4846 ms na trí bhábhta, agus 13325 / 14611 / 15105 ms do rsync; níor threoraigh aon luach mínormálta i mbealach amháin an tátal.
2. Tagann an buntáiste ag comhaid bheaga ó bhunú nasc agus ó innéacsú buaice: caithfidh freastalaí rsync gach babhta na comhaid a liostú arís agus comhaontú a dhéanamh gach comhad; tarraingíonn `msync` an fillteán iomlán in aon shéisiún amháin, agus tá 953 ms gar don íosluach do rith fillteán áitiúil agus 1000 `rename`.
3. Ar mhéadú 1 MiB, ní chuirtear ach 1.86 MB ar líne, `reused_bytes=132414144`, rud a léiríonn go bhfuil athúsáid CDC ag obair; cé nach n-íocann rsync ach as na bloic éagsúla, caithfidh sé fós deimhniú rollta a dhéanamh ar 128 MiB, agus caitear 9.5 s den chuid is mó ar an CPU áitiúil. Bhí an chéad babhta ag 1574 ms níos airde ná 1078 / 1048 ms na bhbabhtaí ina dhiaidh; ba é sin costas an chéad athbhunú innéacsa bloic, agus ba cheart féachaint ar na babhtaí ina dhiaidh don staid chobhsaí.

#### Athdhéanamh

```bash
# Maitrís treo ilchórais (cur i bhfeidhm amháin; leig naisc a theipeadh thart agus coinnigh cuid de na torthaí)
bun msync/bench/run_matrix.js

# Simuláid netns aon-nod: RTT 100 ms, caillteanas pacáiste 1%, 4 phort
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Róin neamhiomlána: Níor chríochnaigh `s5_inc_mid` ó c1→n1 ná `s2`–`s5` ó sea→n1 mar théarmaigh SSH ag an taobh eile; is í 30 s an teorainn íochtarach don rsync ó n1→sea. Ní dhéanann na heasnaimh thuas difear don chonclúid nach bhfuil "msync níos moille ná rsync in aon chás inbhraite".
