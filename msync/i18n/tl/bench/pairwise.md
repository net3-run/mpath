### Direktong link sa public network

Sa mga public host na kayang direktang kumonekta, isagawa ang pares-pares na test sa mga directed link: i-deploy nang hiwalay ang bawat link, pagkatapos ay sunud-sunod na patakbuhin ang hanggang 5 senaryo, upang maiwasan ang cache bias mula sa “parehong machine ang nagsisilbing client at server.” May kabuuang 11 link at 48 valid na senaryo; hindi isinama ang ibang kombinasyon dahil sa firewall, NAT, o SSH timeout.

Paraan ng pagsubok: 4-port UDP aggregation, `highspeed` congestion control, at `--no-gitignore`; ang kabilang dulo ay `msync serve --once`, ang client ay `msync push`. Ang `rsync` ay gumagamit ng `-a` at iisang na-deploy na corpus tree ang ginagamit kasama ng `msync`. Ang maximum timeout bawat pagtakbo ay 30 s; kung mag-timeout, itatala ito bilang “panalo sa timeout” at hindi gagawa ng pekeng halaga.

#### Pangkalahatang-ideya ng mga link

| Link        | Bilang ng senaryo | Kabuuang msync | Kabuuang rsync | Kabuuang acceleration | Geometric mean bawat senaryo |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Nag-timeout | Nanalo dahil sa timeout |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Pagsusuri sa bilis ayon sa sitwasyon

`s1_xz`: humigit-kumulang 16 MiB na hindi ma-compress na `.tar.xz`; `s2_tar`: humigit-kumulang 18 MiB na ma-compress na `.tar`; `s3_small`: humigit-kumulang 2000 maliliit na file; `s4_inc_tail` / `s5_inc_mid`: nagdaragdag ng 64 KiB na dulo / gitnang bahagi sa isang umiiral na kopya.

| Link      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Nag-timeout | Nag-timeout | Nag-timeout |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Ano ang ipinapakita ng datos

1. Ang mga link na may mataas na RTT at packet loss ang pangunahing hamon. Ang mga cross-continent na link tulad ng c1→sea, c2→n1, at c3→n1 ay nananatili sa 2.5–4.7 beses na mas mabilis; sa direksyong n1→sea, lahat ng tatlong sitwasyon ng rsync ay nag-timeout sa loob ng 30 s, habang ang msync ay natatapos pa rin sa loob ng 13–15 s. Ipinapakita nito na ang isang solong TCP ay hindi na epektibo kapag magkasabay ang mataas na BDP at random na packet loss, samantalang ang multi-port UDP aggregation + BBR-style bandwidth probing ay patuloy pa ring nakakapagpadala ng data.
2. Sa mga link na may mababang RTT, mas maliit ang pakinabang. Ang dulo/gitnang bahagi ng local→sea ay 1.10–1.45 beses lamang, at ang hindi ma-compress na solong file sa sea→n1 ay 1.16 beses lamang. Kapag mababa ang RTT, hindi pa napipigilan ng RTT ang pipeline ng rsync, kaya ang handshake, pagbuo ng link, at pagkumpirma sa bawat block ng msync ay nagiging nakapirming gastos; hindi ito bottleneck sa throughput, kundi problema sa pag-apekto ng overhead sa maliliit na gawain.
3. Ang sitwasyon ng maliliit na file ay nakadepende sa directory index, hindi sa line speed. Ang s3_small ay 1.45–3.53 beses sa 9 na nasusukat na link, na mas mababa kaysa sa karamihan ng malalaking file sa parehong link; ang paghahati, pagbuo ng summary, at pagsulat sa disk ng 2000 file ay kumakain ng malaking bahagi ng oras. Para sa karagdagang pag-optimize, dapat unahin ang index at disk-write pipeline sa halip na magdagdag pa ng mga port.
4. Ang incremental na sitwasyon ay limitado pa rin ng “paghahambing muna ng summary”. Kahit 64 KiB lang ang idinaragdag, kailangan pa ring i-scan ng msync ang buong index; matapos i-amortize sa loob ng 3–7 segundong paglilipat ng malalaking file, 1.6–3.1 beses pa rin ito, ngunit ang aktwal na oras ay pinangungunahan na ng pag-traverse sa index.

#### Mga bottleneck at simulation

Sa pagitan ng dalawang network namespace sa iisang makina, gumamit ng `tc netem` para mag-inject ng 100 ms RTT at random na packet loss (1% sa bawat direksyon). Matapos ihiwalay ang ingay mula sa pampublikong internet, muling nilikha ang bottleneck:

| Eksperimento                                      | Resulta                                                    | Konklusyon                                      |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% packet loss, 10 / 16 MSS                      | 1.55 s / 1.46 s                                              | 6% na mas mabilis ang 16 MSS, at 1.58 beses pa ring mas mabilis kaysa sa rsync |
| 0% packet loss, 20 / 32 MSS                      | 1.41 s / 1.34 s                                              | Mas mabilis sa malinis na link, ngunit tingnan ang dalawang sumusunod na resulta |
| 32 MSS + path black hole                           | Bumalik ang PMTUD sa 0.26 s → humigit-kumulang 3 s              | Matapos magdagdag ng small-packet confirmation ping, bumalik sa 0.26 s |
| 24 MSS pataas + 128 KiB multi-path                 | Nabigo ang test ng hio sa apat na path                       | Ang maliliit na transfer ay napupunta sa iisang path; hindi ginagamit ang 24 MSS pataas |
| 1% packet loss, 10 / 16 / 20 MSS                   | 1.64 / 1.53 / 1.50 s                                         | 7% na mas mabilis ang 16 MSS |
| 5% packet loss, 10 / 16 / 20 MSS                   | 1.82 / 1.68 / 1.97 s                                         | Nagkaroon ng biglaang packet loss sa 20 MSS; pinakamatatag ang 16 MSS |
| 0% packet loss, parehong link, rsync                | 2.31 s                                                       | 1.58 beses na mas mabilis ang 16 MSS |
| 1% packet loss, rsync sa parehong link                        | 2.78 s                                                   | 16 MSS, 1.82 beses na mas mabilis                     |
| 1% packet loss, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Sa ilalim ng packet loss, tanging `highspeed` ang magagamit           |
| 5% packet loss, 1 / 2 / 4 na port                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | Pinakamainam ang 4 na port; ang 1 port ay mas mabagal na kaysa sa rsync na 3.64 s |
| 1% packet loss, 4 / 8 na port                          | 1.55 s / 1.62 s                                          | Walang pakinabang ang 8 port; panatilihin ang 4 na port             |
| 1% packet loss, FEC 0 / 1 / 2 parity packet                | 1.64 s / 3.50 s / 2.50 s; online bytes 16.7 / 30.5 / 49.7 MB | Walang matatag na benepisyo ang FEC; sa halip ay pinapabagal ito ng window at redundancy    |

Batay dito, ipinatupad ang dalawang kaakibat na pagbabago:

- Kapag nawala nang sunud-sunod ang 3 malalaking packet at walang kamakailang ACK para sa maliliit na packet, ang `PmtudState` ay kusang magpapadala ng Ping na mas maliit kaysa sa MTU; kapag nakatanggap ng Pong, mamarkahan nito ang path bilang “reachable para sa maliliit na packet,” para mabilis na makabalik ang blackhole at hindi na umasa sa maliliit na packet traffic mula sa application layer. Bago ang fix, pinalawig ng 32 MSS ang pagbabalik ng `mixed_traffic_blackhole` mula 0.26 s patungong humigit-kumulang 3 s; pagkatapos ng fix, bumalik ito sa 0.26 s, at hindi na rin magkakaroon ng maling paghatol ang `general_loss`.
- Kinukuha ng sync session ng `msync` ang 16 MSS, habang ang `mpath-core` library ay nananatili sa default na IW10 para hindi maapektuhan ang mga non-synchronous caller. Mas mabilis ang 20 MSS sa 0% packet loss (1.41 s), pero bumababa ito sa 1.97 s sa 5% packet loss; ang 24 MSS pataas ay magdudulot ng pagsisiksik ng 128 KiB na transfer sa isang path. Ang 16 MSS ay 6%/7%/8% na mas mabilis sa 0/1/5% packet loss, at pantay pa ring ginagamit ang apat na path.

Bumabalik din ang FEC: sa 1% packet loss, pinalalaki ng 1/2 parity packet ang online bytes sa 1.8/3.0 beses, pero ang oras ng pagkumpleto ay tumaas pa mula 1.64 s patungong 3.50/2.50 s; sa kasalukuyang code, wala itong matatag na saklaw kung saan epektibo, kaya hindi ito isinasama sa `--fec-parity` parameter para maiwasan ang maling paggamit.

Panghuling konklusyon: ang `highspeed` + 4 na port + 16 MSS ang pinakamatatag na kombinasyon sa kasalukuyan; mas malaking initial window ay nakakalamang lamang sa malinis na link, pero bumababa kapag may packet loss o maliliit na multi-path transfer. Sa yugtong ito, ipinatupad ang benchmark reproducibility (isang deployment para patakbuhin ang buong matrix, paghihiwalay ng bawat failed link, pagpapanatili ng ilang resulta, retry ng rsync daemon) at PMTUD small-packet confirmation; hindi isinama ang FEC parameter.

#### Tunay na link A/B

Sa mga public network link, salitan na pinatakbo ang 10 MSS at 16 MSS client gamit ang parehong 15.13 MiB na non-compressible file, 5 round bawat grupo, at pinanatili ang parehong bersyon ng server; kinuha ang `elapsed_ms` mula sa sync engine:

| Link   | Median ng 10 MSS | Median ng 16 MSS | Paired geometric mean | Mga panalo |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Ang nasukat na packet loss rate sa dalawang link ay 9–27% at 5–12% ayon sa pagkakasunod-sunod, mas mataas kaysa sa 1% sa simulation, pero mas mabilis pa rin ang 16 MSS sa 4/5 round, na nagpapakitang hindi lang sa malinis na link nakukuha ang benepisyo. Bawat grupo ay may isang round ng pagbabalik, na dahil sa pagbabago-bago ng public network, at walang tuloy-tuloy na trend.

#### n1→c1 direksyon ng pull A/B (2026-11)

Para maiwasan ang direction bias dahil sa pagsusuri lamang sa `push`, gumamit din ng `msync pull` at `rsync` daemon para sa pull comparison sa parehong pares ng public network host. Ang server na n1 ay may hawak na 132 MiB na corpus (128 MiB na non-compressible `rand.bin` + 1000 na 4 KiB na maliliit na file); bawat round, nililinis ng client na c1 ang target directory bago muling i-pull; gumamit ang msync ng 4 na UDP port, habang ang rsync ay gumamit ng iisang TCP. Salitan na pinatakbo ang 3 round bawat grupo, kinuha ang median, at isinama sa oras ang pag-startup ng proseso at pagsulat sa disk.

| Senaryo                   | Median ng msync | Median ng rsync |  Pabilis |           Online bytes ng msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Buong 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| 1000 maliliit na file lang       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Mayroon nang kopya, binago ang 1 MiB sa remote |    1078 ms |    9860 ms | 9.15x | 1.86 MB (ginamit muli ang 132.4 MB) |

Tatlong obserbasyon:

1. Ang full pull ng malaking file ay nanatiling humigit-kumulang 3 beses na mas mabilis: 5129 / 4690 / 4846 ms sa tatlong round, habang ang rsync ay 13325 / 14611 / 15105 ms; walang iisang round na may abnormal na value na nakapagdomina sa konklusyon.
2. Ang bentahe sa maliliit na file ay nagmumula sa pagbuo ng link at batch indexing: kailangang i-enumerate at i-negotiate ng rsync daemon ang bawat file sa bawat round, habang isang session lang ang ginagamit ng msync para i-pull ang buong directory; ang 953 ms ay malapit na sa pinakamababang oras para sa local directory traversal at 1000 `rename`.
3. Ang 1 MiB incremental transfer ay nagpadala lang ng 1.86 MB na online bytes, `reused_bytes=132414144`, na nagpapakitang gumana ang CDC reuse; kahit na nagpadala lang din ng mga pagkakaiba ang rsync, kailangan pa rin nitong gawin ang rolling checksum sa 128 MiB, kaya ang 9.5 s ay pangunahing ginugol sa local CPU. Ang unang round na 1574 ms ay mas mataas kaysa sa sumunod na dalawang round na 1078 / 1048 ms dahil sa gastos ng unang pagbuo ng block index; sa steady state, dapat tingnan ang huling dalawang round.

#### Reproduksyon

```bash
# Multi-host directional matrix (isang beses lang i-deploy; laktawan ang failed link at panatilihin ang ilang resulta)
bun msync/bench/run_matrix.js

# Simulasyon ng netns sa iisang makina: 100 ms RTT, 1% packet loss, 4 port
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Mga hindi tapos na item: Hindi natapos ang `s5_inc_mid` mula c1→n1 at ang `s2`–`s5` mula sea→n1 dahil nag-timeout ang SSH sa kabilang panig; ang rsync mula n1→sea ay 30 s ang lower bound sa timeout. Hindi naaapektuhan ng mga kulang na ito ang konklusyon na "hindi mas mabagal ang msync kaysa sa rsync sa lahat ng nasusukat na scenario."
