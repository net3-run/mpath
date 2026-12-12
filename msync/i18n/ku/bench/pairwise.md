### Lînkên arastekirî yên tora giştî

Di navbera hosteyên tora giştî yên ku rasterast dikarin bi hev re têkilî daynin de, lînkên arastekirî bi cotan tên pîvandin: her lînk carekê bi serbixwe tê bicihkirin, paşê bi rêz heta 5 senaryo tên xebitandin, da ku ji aliyê depokirina demkî ya "heman makîneyê hem wekî xerîdar û hem jî wekî xizmetkar" kar kirinê were dûrketin. Bi giştî 11 lînk û 48 senaryoyên derbasdar hene; kombînasyonên din ji ber firewall, NAT an jî derengmayîna SSH nehatine têxistin.

Rêbaza pîvandinê: kombînkirina UDP ya 4 portan, kontrola tixûbdayînê ya `highspeed`, `--no-gitignore`; aliyê din `msync serve --once` e, xerîdar jî `msync push` e. `rsync` `-a` bi kar tîne û bi `msync` re heman dara naverokê ya bicihkirî bi kar tîne. Sînorê herî zêde yê derengmayîna her carê 30 s e; derengmayîn wekî "serkeftina bi derengmayînê" tê tomarkirin û nirxên sexte nayên afirandin.

#### Dîtina giştî ya lînkan

| Lînk      | Hejmara senaryoyan | Giştî ya msync | Giştî ya rsync | Lezandina giştî | Navgîniya geometrîk a senaryoyan |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       derengmayîn | Serkeftina bi derengmayînê |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Rêjeya lezandinê li gorî senaryoyan

`s1_xz`: nêzîkî 16 MiB `.tar.xz`-a nayê kompreskirin; `s2_tar`: nêzîkî 18 MiB `.tar`-a tê kompreskirin; `s3_small`: nêzîkî 2000 pelên biçûk; `s4_inc_tail` / `s5_inc_mid`: li ser kopiyên heyî 64 KiB zêdekirina dawiyê / navîn.

| Lînk      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  derengmayîn |   derengmayîn |     derengmayîn |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Daneyan çi nîşan didin?

1. Lînkên bi RTT-ya bilind û windabûna pakêtan meydana sereke ne. Lînkên derbasparzemînî yên wekî c1→sea, c2→n1 û c3→n1 bi awayekî biîstîqrar di navbera 2.5–4.7 caran de ne; di arasteya n1→sea de her sê senaryoyên rsync bi 30 s derengmayînê bi dawî dibin, lê msync hîn jî di nav 13–15 s de xwe bi dawî dike. Ev nîşan dide ku dema BDP-ya bilind bi windabûna pakêtan a tesadufî re têkildar dibe, tenê TCP êdî kar nake; lê kombînkirina UDP ya bi portan gelek û vedîtina kapasîteyê ya bi şêwaza BBR hîn jî dikare pêşve here.
2. Di lînkên bi RTT-ya nizm de feyde kêm dibe. Zêdekirina dawiyê / navîn a local→sea tenê 1.10–1.45 caran e, û ji bo pela yekane ya nekompreskirî ya sea→n1 ev rêje 1.16 caran e. Dema RTT nizm be, rêza xebatê ya rsync hîn ji aliyê RTT ve nayê astengkirin; destpêka têkiliyê, avakirina lînkê û piştrastkirina her parçeyê ya msync dibin lêçûnên sabît. Ev ne tengahiya kapasîteya veguhastinê ye, lê pirsgirêka belavkirina lêçûnên sabît li ser karên biçûk e.
3. Senaryoyên pelên biçûk bi îndeksa peldankê ve girêdayî ne, ne bi leza xêzê. s3_small li ser 9 lînkên ku hatine pîvandin 1.45–3.53 caran e, ku ji piraniya pelên mezin ên heman lînkê kêmtir e; parçekirin, kurtasî û nivîsandina her yek ji 2000 pelan beşeke berbiçav a demê digirin; ji bo baştirkirina berdewam divê pêşî li ser rêza xebatê ya îndeksê / nivîsandinê were xebitandin, ne ku portên din bên zêdekirin.
4. Senaryoyên zêdekirinê hîn jî bi "pêşî berawirdkirina kurtasiyan" ve sînordar in. Dema tenê 64 KiB tên zêdekirin, msync hîn jî divê tevahiya îndeksê bipêre; piştî belavkirina vê lêçûnê li ser veguhastina pelên mezin a 3–7 çirkeyan, hîn jî 1.6–3.1 caran e, lê dema mutleq êdî ji aliyê gerîna îndeksê ve tê domînandin.

#### Tengahî û simulasyon

Di navbera du navendên torê yên heman makîneyê de, bi `tc netem` RTT-ya 100 ms û windabûna pakêtan a tesadufî (di her arasteyê de 1%) tê çêkirin; piştî veqetandina dengê tora giştî, tengahî ji nû ve tê dubarekirin:

| Ceribandin                                   | Encam                                                    | Encamgirtin                           |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% windabûn, 10 / 16 MSS                     | 1.55 s / 1.46 s                                          | 16 MSS 6% bileztir e, hîn jî 1.58 caran ji rsync bileztir e |
| 0% windabûn, 20 / 32 MSS                     | 1.41 s / 1.34 s                                          | Lînkên paqij bileztir in, lê her du rêzên jêrîn binêre |
| 32 MSS + reşqûla rê                          | vegerandina PMTUD 0.26 s → nêzîkî 3 s                    | Piştî zêdekirina ping-a piştrastkirina pakêtên biçûk, dîsa vegeriya 0.26 s |
| 24 MSS û jortir + 128 KiB pirrê | ceribandina çarrêyî ya hio têk çû | Veguhastinên biçûk di yek rê de teng dibin, ji 24 MSS û jortir nayê bikaranîn |
| 1% windabûn, 10 / 16 / 20 MSS                | 1.64 / 1.53 / 1.50 s                                     | 16 MSS 7% bileztir e                  |
| 5% windabûn, 10 / 16 / 20 MSS                | 1.82 / 1.68 / 1.97 s                                     | Di 20 MSS de windabûna pakêtan a ji nişka ve çêdibe, 16 MSS herî biîstîqrar e |
| 0% windabûn, rsync li ser heman lînkê          | 2.31 s                                                   | 16 MSS 1.58 caran bileztir e          |
| 1% windana pakêtan, heman lînkê rsync                        | 2.78 s                                                   | 16 MSS 1.82 caran bileztir                     |
| 1% windana pakêtan, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | di bin windanê de tenê `highspeed` tê bikaranîn           |
| 5% windana pakêtan, 1 / 2 / 4 port                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4 port herî baş e; 1 port ji rsync bi 3.64 s hêdîtir e |
| 1% windana pakêtan, 4 / 8 port                          | 1.55 s / 1.62 s                                          | 8 port tu sûd nade, li ser 4 port dimînin             |
| 1% windana pakêtan, FEC 0 / 1 / 2 pakêtên cot-tayî                | 1.64 s / 3.50 s / 2.50 s; byteyên serhêl 16.7 / 30.5 / 49.7 MB | FEC tu qezencê domdar nade, berevajî ji ber pencere û zêdebûnê hêdîtir dibe    |

Li ser vê bingehê du guhertinên alîkar hatin pêkanîn:

- `PmtudState` dema 3 pakêtên mezin li pey hev winda bibin û di demeke nêzîk de ACK-ya pakêtên biçûk tune be, bi faalî Ping-ek ji MTU biçûktir bide; dema Pong were wergirtin, ew rêçê wekî "pakêtên biçûk digihîjin" nîşan bide, da ku rehetbûna qula reş zû bibe û êdî bi herikîna pakêtên biçûk a qata sepandinê ve girêdayî nebe. Berî sererastkirinê 32 MSS rehetbûna `mixed_traffic_blackhole` ji 0.26 s ber bi nêzîkî 3 s ve dereng dikir; piştî sererastkirinê dîsa 0.26 s bû û `general_loss` jî xelet natevbigire.
- Ji bo civînên hevdemkirinê yên `msync` 16 MSS tên hilbijartin; kîtêba `mpath-core` bi standard hîn jî IW10 diparêze, da ku bandorê li wan kesên ku civînên hevdem nakin neke. 20 MSS di 0% windanê de bileztir e (1.41 s), lê di 5% windanê de dadikeve 1.97 s; 24 MSS û jortir wê veguhastina 128 KiB li ser yek rêçê kom bike. 16 MSS di 0/1/5% windanê de bi rêzê 6%/7%/8% bileztir e û her çar rêç hîn jî bi awayekî wekhev tên bikaranîn.

FEC jî bi heman awayî paşve dikeve: di 1% windanê de 1/2 pakêtên cot-tayî byteyên serhêl 1.8/3.0 caran zêde dikin, lê dema temamkirinê ji 1.64 s dibe 3.50/2.50 s; di koda heyî de qadeke bikaranînê ya domdar tune ye, ji ber vê yekê neyê zêdekirina parametreya `--fec-parity`, da ku ne bi xeletî neyê bikaranîn.

Encama dawî: `highspeed` + 4 port + 16 MSS niha kombînasyona herî stabîl e; pencereya destpêkê ya mezintir tenê li lînkên paqij serkeftî ye, lê dema windana pakêtan an veguhastinên biçûk ên pir-rêçê derkevin, performansa wê dadikeve. Di vê dorê de dubarebariya pîvanan hat pêkanîn (yek caran bicihkirin û tevahiya matrîsê xebitandin, her lînk bi serê xwe têk birin, hin encaman par

#### Lînkên rastîn A/B

Li ser lînkên tora giştî, bi heman pelê nekompreskirî yê 15.13 MiB, xerîdarên 10 MSS û 16 MSS bi awayekî navberî tên xebitandin; her kom 5 dor, servera heman guhertoyê diparêze, û `elapsed_ms` ya motorê senkronîzasyonê tê girtin:

| Lînk   | Nîvqîmeta 10 MSS | Nîvqîmeta 16 MSS | Navgîna geometrîk a cot | Serkeftin |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Rêjeyên windabûna pakêtan ên pîvandî yên du lînkên bi rêzê 9–27% û 5–12% in, ji ya simulasyonê ya 1% gelek bilindtir in; lê 16 MSS hîn jî di 4/5 doran de bileztir e, nîşan dide ku ev kêşandin ne tenê ji lînkên paqij e. Di her komê de yek dor paşveketin heye; ev ji hejandina tora giştî ye û tu meylek domdar nîne.

#### A/B ya aliyê kişandina n1→c1 (2026-11)

Ji bo ku tenê pîvandina `push` bibe sedema alîgirîya aliyê, bi `msync pull` û daemona `rsync` li ser heman cotê hosteyên tora giştî berawirdkirina kişandinê jî tê kirin. Servera n1 naveroka 132 MiB dihewîne (128 MiB `rand.bin` a nekompreskirî + 1000 pelên biçûk ên 4 KiB); xerîdarê c1 di her dorê de peldanka armancê vala dike û ji nû ve dikişîne; msync 4 portên UDP bi kar tîne, rsync jî tenê yek TCP. Her kom 3 dor bi awayekî navberî tê xebitandin, nîvqîmet tê girtin, û demjimêr destpêkirina pêvajoyê û nivîsandina li dîskê jî dihewîne.

| Senaryo                   | Nîvqîmeta msync | Nîvqîmeta rsync |  Lezandin |           Byteên serhêl ên msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Kişandina tevahî 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Tenê 1000 pelên biçûk       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Kopî heye, aliyê dûr 1 MiB diguherîne |    1078 ms |    9860 ms | 9.15x | 1.86 MB (132.4 MB ji nû ve bi kar tîne) |

Sê çavdêrî:

1. Kişandina tevahî ya pelên mezin bi awayekî stabîl li dora 3 qatî dimîne; di sê doran de bi rêzê 5129 / 4690 / 4846 ms, rsync jî 13325 / 14611 / 15105 ms. Tu nirxek anormal di yek dorê de encamê serdest nake.
2. Sûda pelên biçûk ji avakirina lînkê û indekskirina komî tê: daemona rsync di her dorê de divê ji nû ve hemû pelan rêz bike û ji bo her yekê danûstandinê bike; msync bi yek seansê tevahiya darê peldankan dikişîne. 953 ms jixwe nêzî sînorê jêrîn ê gerandina peldanka herêmî û 1000 caran `rename` e.
3. Zêdekirina 1 MiB tenê 1.86 MB byteên serhêl dişîne, `reused_bytes=132414144`; ev nîşan dide ku ji nû ve bikaranîna CDC bandor kiriye. Herçiqas rsync jî tenê blokkên cudahiyê dişîne, dîsa divê ji bo 128 MiB kontrol

#### Dîsa çêkirin

```bash
# Matrisa aliydar a pir-maşîn (carekê belav bike, zincîrên têkçûyî derbas bike û beşek ji encaman biparêze)
bun msync/bench/run_matrix.js

# Simulasyona netns a yek-cîhî: RTT-ya 100 ms, windakirina pakêtan a 1%, 4 port
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Parçeyên neqediyayî: `s5_inc_mid` ji c1→n1 û `s2`–`s5` ji sea→n1 ji ber dema bendê ya SSH ya aliyê dijî neqediyane; rsync ji n1→sea bi sînorê jêrîn ê dema bendê ya 30 s e. Kêmasiyên jorîn bandorê li encama "msync di hemû senaryoyên pîvanbar de ji rsync ne hêdîtir e" nakin.
