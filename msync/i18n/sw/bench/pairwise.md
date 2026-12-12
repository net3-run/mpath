### Kiungo cha

Kati ya mahost ya mtandao wa umma yanayoweza kuunganishwa moja kwa moja, fanya majaribio ya viungo vyenye mwelekeo kwa jozi: kila kiungo likawekwe moja kwa moja, kisha hali zisizozidi 5 zijarishe kwa mpangilio, kuepuka upungufu wa kachia unaoletwa na “mekani moja kutekeleza kazi ya mteja na mtoa huduma pamoja”. Viungo 11 kwa jumla, hali 48 zenye uhalali; michanganyiko nyingine haijajumuishwa kwa sababu ya maaingwa, NAT au muda wa SSH kufikia kikomo.

Vipimo vya jaribio: ukusanyaji wa UDP wa mita 4, udhibiti wa msongamano wa `highspeed`, `--no-gitignore`; upande mwingine ni `msync serve --once`, kiyeye cha mteja ni `msync push`. `rsync` inatumia `-a`, na mti mmoja wa data uliowekwa uliokuwa na `msync`. Kikomo cha muda wa kushindwa ni 30 s kwa jaribio moja; kama muda unapita kikomo, hali huandikwa kama “ushindi wa muda uliopitwa”, hakuna thamani za upanuzi.

#### Muhtasari wa Viungo

| Kiungo      | Idadi ya hali | Jumla ya msync | Jumla ya rsync | Uharakishaji wa jumla | Kati ya kijiometri kwa hali |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Muda uliopitwa | Ushindi wa muda uliopitwa |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Uwiano wa Uharakishaji kwa Hali

`s1_xz`: takribani 16 MiB ya `.tar.xz` isiyo na uwezo wa kubanwa; `s2_tar`: takribani 18 MiB ya `.tar` inayoweza kubanwa; `s3_small`: takribani faili ndogo 2000; `s4_inc_tail` / `s5_inc_mid`: kuongeza kiongeza cha 64 KiB mwishoni / katikati kwenye nakala iliyopo.

| Kiungo      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Muda uliopitwa |   Muda uliopitwa |     Muda uliopitwa |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Data Zinaonyesha Nini

1. Viungo vyenye RTT ya juu na kupoteza pakiti ndiko mshujaa mkuu. Viungo vya kati ya bara kama c1→sea, c2→n1, c3→n1 vinaendelea kuonyesha uharakishaji wa mara 2.5–4.7; katika mwelekeo wa n1→sea, hali zote tatu za rsync zilizifia kikomo cha 30 s, msync bado ikikamilisha ndani ya 13–15 s, inaonyesha kiungo kimoja cha TCP kimeshindikwa wakati BDP kubwa inapotumiana na kupoteza pakiti kwa nasibu, ili ukusanyaji wa UDP wenye mita nyingi + uchunguzi wa upana wa bendi wa mtindo wa BBR bado unaweza kuendeleza data.
2. Manufaa katika viungo vyenye RTT ya chini yamepungua. Kiongeza cha mwishoni/katikati cha local→sea ni mara 1.10–1.45 tu, faili moja isiyo na uwezo wa kubanwa katika sea→n1 ni mara 1.16. RTT inapokuwa chini, mfululizo wa rsync bado haujamzuiwa na RTT; mshikiliaji, kuanzisha kiungo na uthibitisho wa kila kipande wa msync huwa gharama thabiti; hili si upinzani wa kupitisha data, bali ni suala la kugawanya gharama kwa kazi ndogo.
3. Hali za faili ndogo hutegemea fahirisi ya saraka badala ya kasi ya mstari. s3_small katika viungo 9 vilivyoweza kupimwa ni mara 1.45–3.53, chini ya ule wa faili kubwa katika viungo vingi vilevile; kugawanya vipande vya faili 2000, michanganyiko yao na kuingiza kila faili kwenye diski yanachukua sehemu kubwa. Kuboresha zaidi linapaswa kuanza na mfululizo wa fahirisi/kuandika kwenye diski, sio kuongeza mita zaidi.
4. Hali za kiongeza bado zinalazimishwa na sharti la “kwanza kulinganisha michanganyiko”. Kukiongezwa 64 KiB tu, msync bado inahitaji kutafuta fahirisi nzima; baada ya kugawanya gharama kwenye uhamishaji wa faili kubwa wa sekunde 3–7, bado kuna mara 1.6–3.1, lakini muda halisi umeshalengwa na kutafuta fahirisi.

#### Upinzani na Uigaji

Kati ya nafasi mbili za jina la mtandao kwenye kompyuta moja, `tc netem` hutumika kuingiza RTT ya 100 ms na kupoteza pakiti kwa nasibu (1% kwa kila mwelekeo). Baada ya kutenga kelele za mtandao wa umma, upinzani huo unarejelewa:

| Jaribio                                         | Matokeo                                                     | Hitimisho                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| Kupoteza pakiti 0%, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS ni haraka kwa 6%, bado ni haraka mara 1.58 kuliko rsync    |
| Kupoteza pakiti 0%, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Kiungo safi ni haraka zaidi, lakini tazama mihimili miwili ifuatayo            |
| 32 MSS + shimo nyeusi la njia                            | PMTUD inarudi nyuma 0.26 s → takriban 3 s                               | Baada ya kuongeza ping ya kuthibitisha pakiti ndogo, muda unarudi 0.26 s     |
| Zaidi ya 24 MSS + njia nyingi za 128 KiB                 | Jaribio la njia nne la hio limekosa                                      | Uhamishaji mdogo hujikusanya kwenye njia moja; 24 MSS na zaidi hazitumiki |
| Kupoteza pakiti 1%, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS ni haraka kwa 7%                          |
| Kupoteza pakiti 5%, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS hupata kupoteza pakiti kwa ghafla; 16 MSS ndiyo thabiti zaidi      |
| Kupoteza pakiti 0%, rsync kwenye kiungo kilekile                        | 2.31 s                                                   | 16 MSS ni haraka mara 1.58                     |
| Uguru wa 1% pakiti, rsync kwenye mkondo mmoja | 2.78 s | 16 MSS inakua mara 1.82 |
| Uguru wa 1% pakiti, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps | Chini ya uguru wa pakiti tu `highspeed` inatumika |
| Uguru wa 5% pakiti, mawingu 1 / 2 / 4 | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s) | Mawingu 4 ni bora; mwingu 1 tayari ni polepole kuliko rsync 3.64 s |
| Uguru wa 1% pakiti, mawingu 4 / 8 | 1.55 s / 1.62 s | Mawingu 8 haina faida, endelea na mawingu 4 |
| Uguru wa 1% pakiti, FEC pakiti za uwiano 0 / 1 / 2 | 1.64 s / 3.50 s / 2.50 s; baiti za mtandaoni 16.7 / 30.5 / 49.7 MB | FEC haina faida imara, bali inapunguzwa kwa mwindao na upakuzi |

Kulingana na hayo, marekebisho mawili ya mkondo yamefanyika:

- `PmtudState` inapotofautisha pakiti kuu 3 mfululizo kutoweka bila ACK ya pakiti ndogo za karibuni, inatuma Ping ndogo kuliko MTU; ikipokea Pong, njia hiyo hukamilishwa kama "pakiti ndogo zinaweza kufika", na kurudi haraka ya shimo lisiloona kulitegemea msingano wa pakiti ndogo ya ngazi ya matumizi. Kabla ya marekebisho, MSS 32 ilitolea kurudi kwa `mixed_traffic_blackhole` kutoka 0.26 s hadi takriban 3 s, baada ya marekebisho inarudi 0.26 s, `general_loss` haitajikosea tena.
- Mikutano ya usawazishaji wa `msync` inatumia MSS 16, maktaba ya `mpath-core` bado inaendelea kuthibitisha IW10 kama chaguo-msingi, kugeuza athari kwa watumiaji wasio na usawazishaji. MSS 20 ni mwepesi zaidi kwa 0% uguru wa pakiti (1.41 s), lakini kwa 5% uguru unashuka hadi 1.97 s; zaidi ya MSS 24 itasababisha uhamishaji wa 128 KiB kufunga kwenye njia moja. MSS 16 ni mwepesi 6%/7%/8% kwa 0/1/5% uguru wa pakiti, na njia nne bado zinatumiwa kwa usawa.

FEC pia inashuka: chini ya 1% uguru wa pakiti, pakiti za uwiano 1/2 zinaweza kuongeza baiti za mtandaoni hadi mara 1.8/3.0, wakati wa kukamilika unakuwa 3.50/2.50 s badala ya 1.64 s; katika msimbo wa sasa hakuna eneo imara la matumizi, hivyo haijumuishwi katika kipengele cha `--fec-parity`, ili kuzuia matumizi yasiyo sahihi.

Hitimisho la mwisho: `highspeed` + mawingu 4 + MSS 16 ni mchanganyiko imara zaidi kwa sasa; mwindao mkubwa wa awali huhusika tu kwenye mkondo safi, ikikutana na uguru wa pakiti au uhamishaji ndogo wa njia nyingi hushuka. Ziki-unda mwenendo unaoweza kufanywa upya (kutengeneza mara moja kutumia matriki yote, kutengeneza mshindo wa kushindwa kwa njia kwa njia, uhifadhi wa matokeo ya sehemu, upingamaji wa rsync daemon) na uthibitisho wa pakiti ndogo za PMTUD, bado haijumuishwi kipengele cha FEC.

#### Mkondo halisi A/B

Kwenye mkondo wa mtandaoni, tumia faili moja isiyo na ukomo wa kushusha 15.13 MiB kufanya mifumo ya 10 MSS na 16 MSS kwa mfululizo, kila kundi zikiwa na raundi 5, seva ikibaki kwenye toleo moja, chukua `elapsed_ms` ya injini ya usawazishaji:

| Mkondo | Median ya MSS 10 | Median ya MSS 16 | Wastani wa kijiometri kwa jozi | Ushindi |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Kipimo halisi cha uguru wa pakiti cha mikondo miwili ni 9–27% na 5–12% katiikati, zikiwa juu sana ya 1% ya uigaji, lakini MSS 16 bado ni mwepesi katika 4/5 raundi, kionyesha faida si ya mkondo safi tu. Kila kundi lina raundi moja ya kushuka, inayotokana na kugusa kwa mtandaoni, hakuna mwelekeo mfululizo.

#### Mwelekeo wa kukamua n1→c1 A/B (2026-11)

Ili kuzuia upimaji wa `push` tu kuathiri mwelekeo, tumia `msync pull` na daemon ya `rsync` kufanya uwekelezi wa kukamua kwenye jozi hiyo ya kompyuta za mtandaoni. Seva n1 ina data 132 MiB (128 MiB isiyo na ukomo wa kushusha `rand.bin` + faili ndogo 1000 za 4 KiB), mteja c1 kila raundi hukatesha kichapisho cha lengo kabla ya kukamua upya; msync hutumia mawingu 4 ya UDP, rsync hutumia TCP moja. Kila kundi linatambua raundi 3 kwa mfululizo, chukua median, kipimo kimejumuisha kuanzisha mchakato na kutuma kwenye diski.

| Hali | Median ya msync | Median ya rsync | Kasi | Baiti za mtandaoni za msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Jumla 132 MiB | 4846 ms | 14611 ms | 3.02x | 138.5 MB |
| Tu faili ndogo 1000 | 953 ms | 9381 ms | 9.84x | 4.2 MB |
| Nakala inayopo, mabadiliko ya 1 MiB kutoka mbali | 1078 ms | 9860 ms | 9.15x | 1.86 MB (kurudia 132.4 MB) |

Machungu matatu:

1. Kukamua faili kubwa kwa jumla inasimama karibu na mara 3, raundi tatu zikiwa 5129 / 4690 / 4846 ms, rsync ikawa 13325 / 14611 / 15105 ms, hakuna thamani ya raundi moja isiyodhibiti matokeo.
2. Faida ya faili ndogo inatokana na uundaji wa mwingiliano na kiaindex ya jumla: rsync daemon kila raundi inahitaji kuorodhesha upya na kuwasiliana kwa faili kwa faili, msync inatumia mkutano mmoja kukamua mizizi yote ya dirakiti, 953 ms inakaribiana na kikomo cha kutafuta dirakiti ya kompyuta na marekebisho 1000 za jina.
3. Ongezeko la MiB 1 linatumia tu baiti 1.86 za mtandaoni, `reused_bytes=132414144`, kionyesha kurudia kwa CDC kinafanya kazi; ingawa rsync pia hutumia sehemu tofauti tu, bado inahitaji kutengeneza uthibitisho wa mzunguko kwa 128 MiB, s 9.5 zinatumiwa hasa kwa CPU ya ndani. Raundi ya kwanza 1574 ms ni kubwa kuliko raundi mbili zifuatazo 1078 / 1048 ms, ni gharama ya uundaji upya wa kiaindex ya bloki mara ya kwanza, hali thabiti inapaswa kutazamwa raundi mbili zifuatazo.

#### Ufanyaji upya

```bash
# Matriki yenye mwelekeo wa kompyuta nyingi (kutengeneza mara moja, mikondo isiyofanikiwa irudishwe na matokeo ya sehemu ihifadhiwe)
bun msync/bench/run_matrix.js

# Uigizaji wa netns ya kifaa kimoja: RTT ya 100 ms, upotevu wa pakiti 1%, port 4
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Vitu visivyo kamili: `s5_inc_mid` kutoka c1→n1 na `s2`–`s5` kutoka sea→n1 hazikamilika kwa sababu ya kizuizi cha muda wa SSH ya upande mwingine; rsync kutoka n1→sea iliingia katika kikomo cha chini cha muda wa sekunde 30. Mapengo haya hayathiri hitimisho kwamba "msync haichepeshwi kuliko rsync katika hali zote zinazowezewa kupimwa".
