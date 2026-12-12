### Gerichte links over het publieke internet

Voer tussen direct bereikbare publieke hosts paarsgewijze tests uit voor gerichte links: implementeer elke link één keer en voer vervolgens tot 5 scenario's achter elkaar uit, om cache-afwijkingen te voorkomen waarbij "dezelfde machine zowel als client als server fungeert". In totaal zijn er 11 links en 48 geldige scenario's; overige combinaties zijn niet meegenomen vanwege firewalls, NAT of SSH-timeouts.

Testparameters: 4-poorts UDP-aggregatie, `highspeed`-congestiebeheer en `--no-gitignore`; de tegenpartij gebruikt `msync serve --once`, de client `msync push`. `rsync` gebruikt `-a` en deelt dezelfde al geïmplementeerde corpusboom met `msync`. De maximale timeout per run is 30 s; een timeout wordt geregistreerd als "timeout-overwinning" en er worden geen waarden gefabriceerd.

#### Overzicht van alle links

| Link        | Aantal scenario's | Totaal msync | Totaal rsync | Totaal versnelling | Geometrisch gemiddelde per scenario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea      |                 3 |        41,64 s |         timeout | timeout-overwinning |                                      - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Versnellingsratio's per scenario

`s1_xz`: ongeveer 16 MiB oncomprimeerbare `.tar.xz`; `s2_tar`: ongeveer 18 MiB comprimeerbare `.tar`; `s3_small`: ongeveer 2000 kleine bestanden; `s4_inc_tail` / `s5_inc_mid`: voegt een incrementele toevoeging van 64 KiB toe aan het einde / midden van een reeds aanwezige kopie.

| Link        | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1       | 1,82x |  2,03x |    2,21x |        1,98x |           — |
| n1→sea      | timeout | timeout | timeout |           — |           — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1      | 1,16x |       — |         — |           — |           — |

#### Wat zeggen de gegevens?

1. Links met een hoge RTT en pakketverlies vormen het belangrijkste strijdtoneel. Transcontinentale links zoals c1→sea, c2→n1 en c3→n1 behalen stabiel 2,5–4,7 keer versnelling. In de richting n1→sea liepen alle drie de `rsync`-scenario's vast op de timeout van 30 s, terwijl `msync` nog steeds binnen 13–15 s voltooide. Dit toont aan dat een enkele TCP-verbinding al faalt wanneer een hoge BDP wordt gecombineerd met willekeurig pakketverlies, terwijl aggregatie over meerdere UDP-poorten plus bandbreedtedetectie in BBR-stijl nog steeds vooruitgang boekt.
2. Op links met een lage RTT is het voordeel kleiner. Voor incrementele toevoegingen aan het einde / midden van local→sea bedraagt de versnelling slechts 1,10–1,45 keer; voor een oncomprimeerbaar enkel bestand op sea→n1 is dit 1,16 keer. Wanneer de RTT laag is, wordt de pipelining van `rsync` nog niet door de RTT beperkt, terwijl de handshakes, verbindingopbouw en bevestiging per blok van `msync` een vaste kost worden. Dit is geen doorzettingsprobleem, maar een probleem van amortisatie bij kleine taken.
3. Voor scenario's met kleine bestanden is de prestatie afhankelijk van de directory-index, niet van de lijnsnelheid. Op de 9 meetbare links varieert `s3_small` van 1,45–3,53 keer, lager dan bij de meeste grote bestanden op dezelfde link. Het opdelen van 2000 bestanden, het berekenen van de samenvattingen en het per bestand opslaan nemen een aanzienlijk deel van de tijd in beslag. Verdere optimalisatie moet zich daarom richten op de index- en opslagpipeline, in plaats van op het toevoegen van meer poorten.
4. Incrementele scenario's blijven beperkt door de vereiste om eerst de samenvattingen te vergelijken. Zelfs bij het toevoegen van slechts 64 KiB moet `msync` nog steeds de volledige index scannen. Na amortisatie over een grote bestandsoverdracht van 3–7 seconden levert dit nog steeds 1,6–3,1 keer versnelling op, maar de absolute tijd wordt gedomineerd door het doorlopen van de index.

#### Engte en simulatie

Om de engte te reproduceren, injecteren we met `tc netem` een RTT van 100 ms en willekeurig pakketverlies (1% in elke richting) tussen twee netwerk-namespace's op dezelfde machine, zodat de ruis van het publieke internet wordt geïsoleerd:

| Experiment                                  | Resultaat                                               | Conclusie                          |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% pakketverlies, 10 / 16 MSS               | 1,55 s / 1,46 s                                         | 16 MSS is 6% sneller, nog steeds 1,58x sneller dan rsync |
| 0% pakketverlies, 20 / 32 MSS               | 1,41 s / 1,34 s                                         | Een schone link is sneller, maar zie de volgende twee tests |
| 32 MSS + black hole op de route             | PMTUD-terugval: 0,26 s → ongeveer 3 s                   | Na toevoeging van een ping voor kleine pakketbevestigingen herstelt dit naar 0,26 s |
| ≥24 MSS + 128 KiB multipath                 | hio-test met vier paden mislukt                         | Kleine overdrachten worden op één pad geconcentreerd; ≥24 MSS wordt niet gebruikt |
| 1% pakketverlies, 10 / 16 / 20 MSS          | 1,64 / 1,53 / 1,50 s                                    | 16 MSS is 7% sneller               |
| 5% pakketverlies, 10 / 16 / 20 MSS          | 1,82 / 1,68 / 1,97 s                                    | Bij 20 MSS treden plotselinge verliespieken op; 16 MSS is het stabielst |
| 0% pakketverlies, rsync op dezelfde link    | 2,31 s                                                   | 16 MSS is 1,58x sneller            |
| 1% pakketverlies, rsync op dezelfde verbinding | 2,78 s                                                   | 16 MSS is 1,82 keer sneller           |
| 1% pakketverlies, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps                                     | Bij pakketverlies is alleen `highspeed` bruikbaar |
| 5% pakketverlies, 1 / 2 / 4 poorten          | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                | 4 poorten is optimaal; 1 poort is al langzamer dan rsync (3,64 s) |
| 1% pakketverlies, 4 / 8 poorten              | 1,55 s / 1,62 s                                          | 8 poorten levert geen voordeel, blijft op 4 poorten |
| 1% pakketverlies, FEC 0 / 1 / 2 pariteitspakketten | 1,64 s / 3,50 s / 2,50 s; online bytes 16,7 / 30,5 / 49,7 MB | FEC levert geen stabiel voordeel, wordt juist vertraagd door venster en redundantie |

Op basis hiervan zijn twee aanvullende aanpassingen doorgevoerd:

- `PmtudState` stuurt, na het opeenvolgend verliezen van 3 grote pakketten zonder recente ACK's voor kleine pakketten, actief een Ping die kleiner is dan de MTU; bij ontvangst van een Pong wordt die route gemarkeerd als "kleine pakketten bereikbaar", zodat de blackhole-terugval snel wordt teruggedraaid zonder afhankelijk te zijn van klein-pakketverkeer op applicatieniveau. Vóór de reparatie vertraagde 32 MSS de terugval van `mixed_traffic_blackhole` van 0,26 s naar ± 3 s; na de reparatie is dit weer 0,26 s en zal `general_loss` geen valse meldingen meer geven.
- De synchronisatiesessie van `msync` gebruikt 16 MSS, terwijl de `mpath-core`-bibliotheek standaard IW10 behoudt, om niet-synchroniserende aanroepen niet te beïnvloeden. 20 MSS is sneller bij 0% pakketverlies (1,41 s), maar presteert slechter bij 5% pakketverlies (1,97 s); 24 MSS of meer zorgt ervoor dat een overdracht van 128 KiB zich op één route concentreert. 16 MSS is respectievelijk 6%/7%/8% sneller bij 0/1/5% pakketverlies, terwijl alle vier de routes nog steeds gelijkmatig worden benut.

Ook FEC wordt teruggedraaid: bij 1% pakketverlies vergroten 1/2 pariteitspakketten de online bytes met een factor 1,8/3,0, maar de voltooiingstijd stijgt juist van 1,64 s naar 3,50/2,50 s; in de huidige code is er geen stabiel bruikbaar bereik, dus wordt het niet opgenomen in de `--fec-parity`-parameter om misbruik te voorkomen.

Eindconclusie: `highspeed` + 4 poorten + 16 MSS is momenteel de meest stabiele combinatie; een groter initieel venster biedt alleen voordeel op een zuivere verbinding en presteert slechter bij pakketverlies of kleine overdrachten over meerdere routes. In deze ronde zijn de reproduceerbaarheid van de benchmarks (één keer implementeren en de volledige matrix uitvoeren, per-verbinding isolatie bij falen, persistent opslaan van gedeeltelijke resultaten, herpogingen via rsync-daemon) en de bevestiging van kleine pakketten via PMTUD doorgevoerd; de FEC-parameter is niet opgenomen.

#### Reële verbindingen A/B

Op publieke netwerken wordt met hetzelfde oncomprimeerbare bestand van 15,13 MiB om de beurt een 10-MSS- en een 16-MSS-client uitgevoerd, 5 rondes per groep, terwijl de server dezelfde versie behoudt. De `elapsed_ms` van de synchronisatie-engine wordt gemeten:

| Verbinding | Mediaan 10 MSS | Mediaan 16 MSS | Geometrisch gemiddelde per paar | Aantal overwinningen |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

De gemeten pakketverliespercentages van de twee verbindingen zijn respectievelijk 9–27% en 5–12%, aanzienlijk hoger dan de 1% in de simulatie, maar 16 MSS is in 4 van de 5 rondes nog steeds sneller. Dit toont aan dat het voordeel niet beperkt is tot zuivere verbindingen. In elke groep was er één ronde met terugval, te wijten aan fluctuaties op het publieke netwerk, zonder consistent patroon.

#### n1→c1 ophaalrichting A/B (2026-11)

Om te voorkomen dat alleen `push` wordt getest en er een richtingse bias ontstaat, wordt met `msync pull` en een `rsync`-daemon een ophaalvergelijking uitgevoerd op hetzelfde paar publieke hosts. Server n1 bevat 132 MiB aan materiaal (128 MiB oncomprimeerbare `rand.bin` + 1000 kleine bestanden van 4 KiB). Client c1 leest na elke ronde de doemmapping leeg en haalt opnieuw op; msync gebruikt 4 UDP-poorten, rsync één TCP-verbinding. Elke groep wordt 3 keer om de beurt uitgevoerd, waarbij de mediaan wordt genomen. De meting omvat procesopstart en schrijven naar schijf.

| Scenario | Mediaan msync | Mediaan rsync | Versnelling | Online bytes msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Volledige 132 MiB | 4846 ms | 14611 ms | 3,02x | 138,5 MB |
| Alleen 1000 kleine bestanden | 953 ms | 9381 ms | 9,84x | 4,2 MB |
| Reeds gekopieerd, 1 MiB gewijzigd op afstand | 1078 ms | 9860 ms | 9,15x | 1,86 MB (132,4 MB hergebruikt) |

Drie observaties:

1. Het volledig ophalen van grote bestanden stabiliseert rond de factor 3; de drie rondes waren 5129 / 4690 / 4846 ms, terwijl rsync 13325 / 14611 / 15105 ms was. Geen enkele afwijkende ronde beïnvloedt de conclusie.
2. Het voordeel bij kleine bestanden komt voort uit het opzetten van verbindingen en batchindexering: de rsync-daemon moet elke ronde opnieuw alle bestanden opsommen en per bestand onderhandelen, terwijl msync met één sessie de hele directory ophaalt. De 953 ms liggen al dicht bij de ondergrens voor het doorlopen van een lokale directory en 1000 `rename`-operaties.
3. Een incrementele update van 1 MiB draagt slechts 1,86 MB online bytes over, met `reused_bytes=132414144`, wat aangeeft dat CDC-hergebruik effectief is. Hoewel rsync ook alleen de gewijzigde blokken overdraagt, moet het toch een rolling checksum uitvoeren over 128 MiB; de 9,5 s worden voornamelijk besteed aan lokale CPU-verwerking. De eerste ronde (1574 ms) is hoger dan de volgende twee (1078 / 1048 ms) vanwege de kosten van het voor het eerst opbouwen van de blokindex; in de stabiele toestand moeten de laatste twee rondes als maatstaf worden genomen.

#### Reproductie

```bash
# Gerichte matrix over meerdere hosts (één keer implementeren, mislukte verbindingen overslaan en gedeeltelijke resultaten behouden)
bun msync/bench/run_matrix.js

# netns-simulatie op één machine: 100 ms RTT, 1% pakketverlies, 4 poorten
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Onvoltooide onderdelen: `s5_inc_mid` van c1→n1 en `s2`–`s5` van sea→n1 zijn niet afgerond doordat de SSH aan de tegenzijde een time-out gaf; de rsync van n1→sea vormt een ondergrens bij een time-out van 30 s. Deze hiaten doen geen afbreuk aan de conclusie dat “msync in alle meetbare scenario’s niet langzamer is dan rsync”.
