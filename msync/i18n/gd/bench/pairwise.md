### Ceanglaichean stiùirichte air an lìonra poblach

Dèan deuchainn phàireach de cheanglaichean stiùirichte eadar ostan lìonra poblach a ghabhas a cho-cheangal gu dìreach: cuir gach ceangal air dòigh gu neo-eisimearrach aon uair, an uair sin ruith astar suas ri 5 suidheachadh, gus bith-bhàs cùl-stòrais "an aon mheacanaism ag obair mar chleachdaiche is mar sheirbheisear" a sheachdadh. Gu lèir 11 ceangal, 48 suidheachadh dearbhte; cha deach na ceanglaichean eile a ghabhail a-steach air sgàth dìon-fuaiseach, NAT no cunn-ama SSH.

Prionnsabalan deuchainn: co-chruinneachadh UDP 4 phort, smachd chonaidh `highspeed`, `--no-gitignore`; an t-ost eile `msync serve --once`, an cleachdaiche `msync push`. Tha `rsync` a' cleachdadh `-a`, còmhla ri `msync` le an aon fhiodh chorpais air a cur air dòigh. Cuibheas cunn-ama aonair 30 s, tha cunn-ama air a chur fo sheanr "buannachd cunn-ama", chan eil àireamhan brùidhte.

#### Àrd-sgrìobhadh nan ceanglaichean

| Ceangal      | Àireamh suidheachaidh | msync iomlan | rsync iomlan | Luathachadh iomlan | Cuibheas giotmigeach gach suidheachadh |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       cunn-ama | buannachd cunn-ama |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Co-mheas luathachaidh a rèir suidheachaidh

`s1_xz`: mu 16 MiB `.tar.xz` nach gabh brùthadh; `s2_tar`: mu 18 MiB `.tar` a ghabh brùthadh; `s3_small`: mu 2000 faidhle bheag; `s4_inc_tail` / `s5_inc_mid`: cuir 64 KiB de dh'atharrachadh crìochnaich / meadhan ris an ìomhaigh a tha ann mu thràth.

| Ceangal      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  cunn-ama |   cunn-ama |     cunn-ama |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Dè a sheallas na h-àireamhan

1. Is e slighean RTT àrd is call-phacaid a th' anns a' phrìomh bhalach. Tha slighean eadar-mìoran c1→sea, c2→n1, c3→n1 seasmhach aig 2.5–4.7 uair; anns an t-sreath n1→sea, dh'fhill rsync aig 30 s anns a h-uile suidheachadh, agus tha msync fhathast a' crìoch 13–15 s, a' sealltainn gu bheil aon shruth TCP air a bhith air a dh'aotruaillean nuair a tha BDP àrd is call-phacaid air thuaiream a' cur ris, fhad 's a tha co-chruinneachadh UDP iomadh-phort le lorg bann-leathainn ann an stoid BBR a' leantainn air adhart.
2. Faodaidh buannachd slighean RTT ìosal a bhith nas lugha. Tha atharrachaidhean crìochnaich/meadhain local→sea dìreach 1.10–1.45 uair, faidhle singilte nach gabh brùthadh sea→n1 1.16 uair. Nuair a tha RTT ìosal, chan eil pìoban-lìn rsync air a ghabhail le RTT fhathast, bidh làimhsgrios, stèidheachadh ceangail is dearbhadh bloca-ris-bloca msync na chosgais sheasmhach; chan e dàillean trì-riamhaich a th' ann, ach duilgheadas amharcadh obrachan beaga.
3. Tha suidheachaidhean faidhl-beag an urra ri fhuineamaid cheann-làimh seach luaths-lìn. Tha s3_small aig 1.45–3.53 uair air 9 ceangal deuchainneil, nas ìsle na faidhlichean mòra aig a' chuid as motha de cheanglaichean san aon t-seòrsachd; tha blacaichean, geàrr-chunntas is sgrìobhadh faidhle-ris-fhidhle airson 2000 faidhle a' gabhail pàirt mhòr, bu chòir dhuinn prìomhachas a thoirt do phìoban-lìn fhuineamaid/sgrìobhadh-chun-nt-siostaim, seach barrachd phortan a chur ris.
4. Tha suidheachaidhean incriment fhathast fo chonainn "geàrr-chunntas an toiseach". Nuair a chuirear dìreach 64 KiB ris, feumaidh msync fhathast an fhùineamaid gu lèir a sganadh; an dèidh amharcadh air gluais faidhlichean mòra 3–7 diogan, tha 1.6–3.1 uair ann fhathast, ach tha an t-ùine dhìreach air a stiùradh le siubhal a' fhùineamaid mu thràth.

#### Dàillean is siolandair

Cuir a-steach 100 ms RTT is call-phacaid air thuaiream (1% ann an gach sreath) eadar dà ainm-àite lìonra aig aon mheacanaism le `tc netem`, agus dèan an dàillean a-rithist an dèidh fuaim lìonra poblach a bhearradh a-mach:

| Deuchainn                                   | Toradh                                                   | Co-dhùnadh                            |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% call, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS nas luaithe 6%, fhathast nas luaithe na rsync 1.58 uair |
| 0% call, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Slighe glan nas luaithe, ach faic an dà rud gu h-ìosal |
| 32 MSS + dubh-thomail slighe                | Tilleadh PMTUD 0.26 s → mu 3 s                           | An dèidh pinc dearbhaidh phacaid bheag a chur ris, tilleadh gu 0.26 s |
| 24 MSS os a chionn + 128 KiB iomadh-shlighe | Deuchainn 4-shlighe hio air a chall                      | Gluasad beag air a shèideadh aig aon shlighe, 24 MSS os a chionn chan eil ga chleachdadh |
| 1% call, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS nas luaithe 7%                 |
| 5% call, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS a' sealltainn call-phacaid bhuird, 16 MSS as seasmhaiche |
| 0% call, aon shlighe rsync                   | 2.31 s                                                   | 16 MSS nas luaithe 1.58 uair         |
| 1% call-pacaidean, rsync air an aon cheangail | 2.78 s | 16 MSS nas luaithe 1.82 uair |
| 1% call-pacaidean, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps | Anns an call, chan eil ach `highspeed` ri fhaighinn |
| 5% call-pacaidean, 1 / 2 / 4 portaichean | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s) | 4 portaichean as fheàrr; tha 1 port nas slaodaiche na rsync aig 3.64 s |
| 1% call-pacaidean, 4 / 8 portaichean | 1.55 s / 1.62 s | Gun bhuannachd le 8 portaichean, cumail ri 4 portaichean |
| 1% call-pacaidean, FEC 0 / 1 / 2 pacaidean co-ionann | 1.64 s / 3.50 s / 2.50 s; bytean air an uèir 16.7 / 30.5 / 49.7 MB | Gun bhuannachd seasmhach bho FEC, air a mhothachadh le uinneag is dùbladh |

Stèidhichte air an sin, chaidh dà atharrachadh còmhla a chur an gnìomh:

- Nuair a thilleaidh `PmtudState` 3 phacaid mhòr an dèidh a chèile gun ACK bho phacaid bheag oirbh, cuiridh e Ping nas lugha na an MTU gu h-acthach; nuair a gheibh e Pong, comharraidh e an slighe sin mar "pacaid bheag ruigsinneach" gus am bi an dubh-fhuine a' tilleadh gu sgiobalta gun a bhith an urra ri sruth pacaidean beaga an ìre bharrachd. Ro an t-atharrachadh, bha 32 MSS a' toirt an tilleadh air `mixed_traffic_blackhole` bho 0.26 s gu timcheall 3 s; às deidh an t-atharrachaidh, thill e gu 0.26 s, agus chan eil `general_loss` a' dèanamh mhearachd a-rèir sin.
- Bheir seònas co-thaobhaichte `msync` 16 MSS, agus bheir an leabharlann `mpath-core` IW10 mar sheòrsa, gus buaidh air gairmichean nach eil co-thaobhaichte a sheachnadh. Tha 20 MSS nas luaithe aig 0% call-pacaidean (1.41 s), ach a' call 5% gu 1.97 s; còrr air 24 MSS a' cuingealachadh 128 KiB air aon shlighe. Tha 16 MSS nas luaithe 6%/7%/8% aig 0/1/5% call-pacaidean, agus tha ceithir slighean fhathast air an cleachdadh gu cothromach.

Tha FEC a' tilleadh cuideachd: aig 1% call-pacaidean, tha 1/2 pacaid co-ionann a' meudachadh bytean air an uèir gu 1.8/3.0 uair, agus tha an ùine crìochnachaidh a' dol bho 1.64 s gu 3.50/2.50 s; chan eil raon sèidh seasmhach sa chòd làithreach, mar sin chan eil paramadair `--fec-parity` air a ghabhail a-steach, gus mì-chleachdadh a sheachnadh.

Co-dhùnadh deireannach: tha `highspeed` + 4 portaichean + 16 MSS na chothrom as seasmhaiche an-dràsta; chan eil uinneag tùsail nas motha a' buannachadh ach air cumhaigean glan, agus bidh i a' call nuair a tha call-pacaidean no gluasad beag air mòran shlighean ann. Ann an cuairt seo, chaidh ath-ghnàthachadh an bhun-stèir (aon stèidheachadh a' ruith a' matrix slàn, sgaradh call gach cumhaig, seasmhaicheadh toraidh pàirteach, ath-ghnàthachadh demon rsync) a chur an gnìomh, còmhla ri dearbhadh pacaidean beaga PMTUD, ach chan eil paramadair FEC air a ghabhail a-steach.

#### A/B air cumhaig fìor

Air cumhaigean eileagaran poibliche, chaidh an aon fhaidhle 15.13 MiB nach gabh brùthadh a chur ann an obair le gaoith 10 MSS is 16 MSS, 5 cearcallan gach buidhnean, an t-seirbheiseach a' cumail an aon bharoin, a' gabhail `elapsed_ms` bho an einsean co-thaobhaichte:

| Cumhaig | Meadhanach 10 MSS | Meadhanach 16 MSS | Cuibheas geoimeatrach caipheadh | Buannachd |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Bha ìre call-pacaidean tomhaiste air an dà chumhaig 9–27% is 5–12% ann an dòigh eadar-dhealaichte, gu math nas àirde na 1% ann an deuchainn, ach bha 16 MSS fhathast nas luaithe ann an 4/5 cearcallan, a' sealltainn nach eil an t-uaire air cumhaigean glan a-mhàin ann. Bha aon chearcall a' tilleadh anns gach buidhnean, co-cheangailte ri call-pacaidean air an eileagaran poibliche, gun bheachd bhuain aig a bheatha.

#### A/B an taobh toirt n1→c1 (2026-11)

Gus caochlàidh taobh a sheachnadh le deuchainn `push` a-mhàin, chaidh `msync pull` is demon `rsync` a chleachdadh air an aon chòplaichean gaoir poibliche airson cothlach toirt. Tha n1 a' cumail 132 MiB de cho-ran (128 MiB `rand.bin` nach gabh brùthadh + 1000 faidhle beag 4 KiB), agus bidh c1 a' falamhachadh an roinn-targaid gach cearcall agus a' toirt air ais; msync a' cleachdadh 4 portaichean UDP, rsync a' cleachdadh aon cheangal TCP. Bha 3 cearcallan eadar-mhalairteach anns gach buidhnean, a' gabhail an àireamh mheadhain, agus bha an ùine a' toirt a-steach togail phròise is sgrìobhadh don dhuilleag.

| Dreach | Meadhanach msync | Meadhanach rsync | Luathachadh | Bytean msync air an uèir |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Slàn 132 MiB | 4846 ms | 14611 ms | 3.02x | 138.5 MB |
| 1000 faidhle beag a-mhàin | 953 ms | 9381 ms | 9.84x | 4.2 MB |
| Eileamaid roimhe, atharrachadh 1 MiB air an taobh eile | 1078 ms | 9860 ms | 9.15x | 1.86 MB (reus 132.4 MB) |

Trì sheallaidhean:

1. Tha toirt slàn faidhle mhòir seasmhach mu 3 uair, na 3 cearcallan 5129 / 4690 / 4846 ms, rsync 13325 / 14611 / 15105 ms, gun luach neo-chùram aon chearball a' stiùireadh an co-dhùnaidh.
2. Tha buannachd nan faidhlichean beaga a' tigh bho chreach cumhaig is innleas mullach: feumaidh demon rsync liosta ùr a dhèanamh is bruidhinn ri gach faidhle anns gach cearcall, bidh msync a' toirt an ìomhaigh dhireachail slàn aon uair, agus tha 953 ms faisg air chrìoch as ìsle le clàr-mhìneachaidh a' phròise is 1000 `rename` sa dhachaigh.
3. Chan eil an t-increas 1 MiB ach 1.86 MB bytean air an uèir, `reused_bytes=132414144`, a' sealltainn gu bheil reus CDC a' dol an gnìomh; chan eil rsync a' cur ach blocaichean eadar-dhealaichte, ach feumaidh e fhathast dearbhadh gluasadach air 128 MiB, agus tha 9.5 s a' fàs anns a' CPU sa chogais. Tha an cearcall toiseach 1574 ms nas àirde na na dhà cearcallan mu dheireadh 1078 / 1048 ms, 's e cosgais toiseach a' dèanamh an innleas bloca a-rithist a th' ann; bu chòir staid seasmhach a choimhead air na dhà cearcallan mu dheireadh.

#### Ath-ghnàthachadh

```bash
# Matrix stiùirichte ioma-gaoir (aon stèidheachadh, cumhaigean a' briseadh a' leumail a-mach is toraidhean pàirteach air an cumail)
bun msync/bench/run_matrix.js

# Simuladh netns aon-mhiotair: 100 ms RTT, 1% call-phacaidean, 4 phort
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Rudan gun chrìochnachadh: cha deach `s5_inc_mid` (c1→n1) no `s2`–`s5` (sea→n1) a chrìochnachadh air sgàth dàna-ìme SSH aig an neach-eile; 's e crìoch ìosal dàna-ìme 30 s a th' ann air an rsync (n1→sea). Chan eil na rudaan a tha a dhìth seo a' toirt buaidh air a' cho-dhùnadh nach eil "msync nas slaodaiche na rsync anns a h-uile suidheachadh a ghabhas tomhas".
