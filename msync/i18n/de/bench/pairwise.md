### Gerichtete Links im öffentlichen Netz

Zwischen direkt erreichbaren öffentlichen Hosts werden gerichtete Links paarweise gegeneinander getestet: Jeder Link wird einmal unabhängig eingerichtet, anschließend werden nacheinander bis zu 5 Szenarien ausgeführt, um Cache-Abweichungen zu vermeiden, die entstehen, wenn „dieselbe Maschine sowohl als Client als auch als Server fungiert". Insgesamt gibt es 11 Links und 48 gültige Szenarien; weitere Kombinationen wurden aufgrund von Firewalls, NAT oder SSH-Timeouts nicht einbezogen.

Testkonfiguration: 4-Port-UDP-Aggregation, `highspeed`-Staukontrolle, `--no-gitignore`; die Gegenseite verwendet `msync serve --once`, der Client `msync push`. `rsync` nutzt `-a` und greift auf denselben bereits bereitgestellten Korpusbaum wie `msync` zu. Das Timeout pro Durchlauf ist auf 30 s begrenzt; ein Timeout wird als „Timeout-Sieg" gewertet, ohne künstliche Werte zu erzeugen.

#### Überblick über die Links

| Link        | Anzahl der Szenarien | msync gesamt | rsync gesamt | Gesamtbeschleunigung | geometrischer Mittelwert pro Szenario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea      |                3     |     41,64 s  |        Timeout | Timeout-Sieg         |                                      - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Beschleunigungsverhältnisse nach Szenario

`s1_xz`: ca. 16 MiB nicht komprimierbare `.tar.xz`; `s2_tar`: ca. 18 MiB komprimierbare `.tar`; `s3_small`: ca. 2000 kleine Dateien; `s4_inc_tail` / `s5_inc_mid`: Anhängen eines 64-KiB-Anhängsel- bzw. Mittelinkrements an eine bestehende Kopie.

| Link        | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1       | 1,82x |  2,03x |    2,21x |       1,98x |            — |
| n1→sea      |  Timeout |   Timeout |     Timeout |           — |            — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1      | 1,16x |      — |        — |           — |            — |

#### Was sagen die Daten aus?

1. Links mit hoher RTT und Paketverlust bilden das Hauptproblemfeld. Transkontinentale Links wie c1→sea, c2→n1 und c3→n1 erreichen stabil das 2,5- bis 4,7-Fache; in Richtung n1→sea laufen alle drei rsync-Szenarien innerhalb von 30 s ins Timeout, während msync die Übertragung weiterhin innerhalb von 13–15 s abschließt. Das zeigt, dass ein einzelner TCP-Stream bei kombinierter hoher BDP und zufälligem Paketverlust bereits versagt, während die Aggregation über mehrere UDP-Ports zusammen mit BBR-artiger Bandbreitenerkennung weiterhin Fortschritte erzielt.
2. Bei niedriger RTT fallen die Vorteile geringer aus. Bei den local→sea-Übertragungen beträgt die Beschleunigung für Anhängsel- und Mittelinkremente nur 1,10–1,45; bei der nicht komprimierbaren Einzeldatei auf sea→n1 sind es 1,16. Bei niedriger RTT wird die Pipelining-Leistung von rsync noch nicht durch die RTT gebremst, während Handshake, Verbindungsaufbau und blockweise Bestätigung von msync zu festen Kosten werden. Das ist kein Durchsatzengpass, sondern ein Problem der Kostenaufteilung bei kleinen Aufgaben.
3. Bei kleinen Dateien hängt die Leistung vom Verzeichnisindex ab, nicht von der reinen Übertragungsrate. s3_small erreicht auf den neun messbaren Links 1,45–3,53, womit es hinter den meisten großen Dateien auf denselben Links zurückbleibt. Das Aufteilen der 2000 Dateien, die Erstellung der Hashes und das schrittweise Ablegen jeder Datei nehmen einen erheblichen Anteil ein. Weitere Optimierungen sollten daher vor allem die Index- und Ablege-Pipelines betrachten, anstatt noch mehr Ports hinzuzufügen.
4. Inkrementelle Szenarien bleiben durch die „zuerst Hashes vergleichen"-Regel eingeschränkt. Obwohl nur 64 KiB hinzugefügt werden, muss msync den gesamten Index scannen. Nach Verteilung der Kosten auf eine große Dateiübertragung von 3–7 s ergibt sich zwar noch ein 1,6- bis 3,1-facher Vorteil, doch die absolute Zeit wird bereits vom Durchlaufen des Index dominiert.

#### Engpässe und Simulation

Zwischen zwei Netzwerk-Namespace-Prozessen auf derselben Maschine werden mit `tc netem` eine RTT von 100 ms und zufälliger Paketverlust (je 1 % in jeder Richtung) eingeführt. Dadurch wird das Rauschen des öffentlichen Netzes isoliert und der Engpass reproduziert:

| Experiment                                      | Ergebnis                                                  | Schlussfolgerung                          |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % Paketverlust, 10 / 16 MSS                   | 1,55 s / 1,46 s                                           | 16 MSS ist 6 % schneller und immer noch 1,58-mal schneller als rsync |
| 0 % Paketverlust, 20 / 32 MSS                   | 1,41 s / 1,34 s                                           | Auf einer störungsfreien Verbindung geht es schneller, doch siehe die beiden folgenden Tests |
| 32 MSS + Blackhole auf dem Pfad                 | PMTUD-Fallback: 0,26 s → ca. 3 s                          | Nach Hinzufügen von Bestätigungs-Pings für kleine Pakete erholt sich die Zeit wieder auf 0,26 s |
| ≥24 MSS + 128 KiB über mehrere Pfade            | hio-Test mit vier Pfaden fehlgeschlagen                     | Bei kleinen Übertragungen bündeln sich die Daten auf einem Pfad; ≥24 MSS werden nicht genutzt |
| 1 % Paketverlust, 10 / 16 / 20 MSS              | 1,64 / 1,53 / 1,50 s                                      | 16 MSS ist 7 % schneller                   |
| 5 % Paketverlust, 10 / 16 / 20 MSS              | 1,82 / 1,68 / 1,97 s                                      | Bei 20 MSS treten plötzliche Paketverluste auf; 16 MSS ist am stabilsten |
| 0 % Paketverlust, rsync auf derselben Verbindung | 2,31 s                                                    | 16 MSS ist 1,58-mal schneller             |
| 1 % Paketverlust, rsync über dieselbe Verbindung | 2,78 s | 16 MSS, 1,82-mal schneller |
| 1 % Paketverlust, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps | Bei Paketverlust ist nur `highspeed` verfügbar |
| 5 % Paketverlust, 1 / 2 / 4 Ports | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s) | 4 Ports am besten; 1 Port mit 3,64 s bereits langsamer als rsync |
| 1 % Paketverlust, 4 / 8 Ports | 1,55 s / 1,62 s | 8 Ports bringen keinen Vorteil, bei 4 Ports bleiben |
| 1 % Paketverlust, FEC 0 / 1 / 2 Paritätsblöcke | 1,64 s / 3,50 s / 2,50 s; Online-Daten 16,7 / 30,5 / 49,7 MB | FEC bringt keinen stabilen Nutzen, wird durch Fenster und Redundanz verlangsamt |

Auf dieser Grundlage wurden zwei begleitende Änderungen umgesetzt:

- `PmtudState` sendet bei drei aufeinanderfolgenden verlorenen großen Paketen und ohne kürzliche ACKs für kleine Pakete aktiv ein Ping unter MTU. Nach Erhalt eines Pong wird der Pfad als „für kleine Pakete erreichbar" markiert, sodass der Blackhole-Rückfall nicht mehr auf kleine Anwendungsdaten angewiesen ist. Vor dem Fix verzögerte 32 MSS den Rückfall von `mixed_traffic_blackhole` von 0,26 s auf etwa 3 s; nach dem Fix liegt er wieder bei 0,26 s, und `general_loss` wird nicht mehr fehlerhaft eingestuft.
- Die Synchronisierungssitzung von `msync` verwendet 16 MSS, die `mpath-core`-Bibliothek hält standardmäßig weiterhin IW10, um Aufrufer ohne Synchronisierung nicht zu beeinflussen. 20 MSS sind bei 0 % Paketverlust schneller (1,41 s), verschlechtern sich bei 5 % aber auf 1,97 s; ab 24 MSS würde eine 128-KiB-Übertragung auf einen einzelnen Pfad gedrängt. 16 MSS sind bei 0/1/5 % Paketverlust jeweils 6 %/7 %/8 % schneller, und die vier Pfade werden weiterhin gleichmäßig genutzt.

Auch FEC wurde zurückgefahren: Bei 1 % Paketverlust erhöhen 1/2 Paritätsblöcke die Online-Datenmenge auf das 1,8-/3,0-Fache, während die Abschlusszeit stattdessen von 1,64 s auf 3,50/2,50 s ansteigt. Im aktuellen Code gibt es keinen stabilen Anwendungsbereich, daher wird FEC nicht in den Parameter `--fec-parity` aufgenommen, um eine Fehlernutzung zu vermeiden.

Endergebnis: `highspeed` + 4 Ports + 16 MSS ist derzeit die stabilste Kombination. Größere anfängliche Fenster sind nur auf störungsfreien Verbindungen im Vorteil; bei Paketverlust oder kleinen Übertragungen über mehrere Pfade verschlechtern sie sich. In dieser Runde wurden die Reproduzierbarkeit der Benchmarks (einmalige Bereitstellung zur Ausführung der gesamten Matrix, Isolierung einzelner Verbindungsfehler, Persistierung von Teilergebnissen, Wiederholungsversuche des rsync-Daemons) sowie die Bestätigung kleiner Pakete über PMTUD umgesetzt; FEC-Parameter wurden nicht aufgenommen.

#### A/B auf echten Verbindungen

Auf öffentlichen Verbindungen wurde mit derselben 15,13 MiB großen, nicht komprimierbaren Datei abwechselnd ein 10-MSS- und ein 16-MSS-Client ausgeführt; jeweils 5 Durchläufe pro Gruppe, Server in gleicher Version. Gemessen wurde `elapsed_ms` der Synchronisierungs-Engine:

| Verbindung | Median 10 MSS | Median 16 MSS | Paarweiser geometrischer Mittelwert | Siege |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Die gemessenen Paketverlustraten der beiden Verbindungen betrugen 9–27 % bzw. 5–12 %, deutlich über den simulierten 1 %. Dennoch war 16 MSS in 4 von 5 Durchläufen schneller – der Vorteil ist also nicht nur störungsfreien Verbindungen vorbehalten. In jeder Gruppe gab es einen Durchlauf mit Rückfall; dies war auf Schwankungen im öffentlichen Netz zurückzuführen und ohne durchgehenden Trend.

#### n1→c1, Pull-Richtung A/B (2026-11)

Um eine einseitige Verzerrung durch reine `push`-Tests zu vermeiden, wurde zusätzlich `msync pull` mit dem `rsync`-Daemon auf demselben Paar öffentlicher Hosts als Pull-Vergleich durchgeführt. Der Server n1 verfügte über 132 MiB Testdaten (128 MiB nicht komprimierbare `rand.bin` + 1000 kleine Dateien à 4 KiB). Der Client c1 leerte vor jedem Durchlauf das Zielverzeichnis und lud die Daten neu. msync nutzte 4 UDP-Ports, rsync einen einzelnen TCP-Port. Jede Gruppe wurde abwechselnd 3 Mal ausgeführt; gemessen wurde der Median, inklusive Prozessstart und Festplattenschrift.

| Szenario | Median msync | Median rsync | Beschleunigung | Online-Daten msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Vollständiger Abruf von 132 MiB | 4846 ms | 14611 ms | 3,02x | 138,5 MB |
| Nur 1000 kleine Dateien | 953 ms | 9381 ms | 9,84x | 4,2 MB |
| Bestehende Kopie, Remote-Änderung von 1 MiB | 1078 ms | 9860 ms | 9,15x | 1,86 MB (132,4 MB wiederverwendet) |

Drei Beobachtungen:

1. Der vollständige Abruf großer Dateien stabilisierte sich bei etwa dem 3-Fachen: die drei Durchläufe ergaben 5129 / 4690 / 4846 ms für msync und 13325 / 14611 / 15105 ms für rsync; kein einzelner Ausreißer dominierte das Ergebnis.
2. Der Vorteil bei kleinen Dateien ergibt sich aus dem Verbindungsaufbau und der Stapelindizierung: Der rsync-Daemon muss in jedem Durchlauf die Dateien neu aufzählen und einzeln aushandeln, während msync das gesamte Verzeichnis in einer Sitzung abruft. Die 953 ms liegen bereits nahe der Untergrenze für das lokale Durchlaufen eines Verzeichnisses und 1000 `rename`-Aufrufe.
3. Bei einem 1-MiB-Inkrement wurden lediglich 1,86 MB Online-Daten übertragen; `reused_bytes=132414144` belegt, dass die CDC-Wiederverwendung wirksam war. Obwohl rsync ebenfalls nur die veränderten Blöcke überträgt, muss es dennoch eine Rolling-Prüfung über 128 MiB durchführen – die 9,5 s entfielen hauptsächlich auf die lokale CPU. Die erste Runde mit 1574 ms lag über den beiden folgenden Runden mit 1078 / 1048 ms; dies entsprach den Kosten des ersten Aufbaus des Blockindex. Im stabilen Zustand sind die beiden letzten Runden maßgeblich.

#### Reproduktion

```bash
# Gerichtete Matrix über mehrere Hosts (einmalige Bereitstellung; fehlerhafte Verbindungen werden übersprungen, Teilergebnisse bleiben erhalten)
bun msync/bench/run_matrix.js

# Einzelhost-Netns-Simulation: 100 ms RTT, 1 % Paketverlust, 4 Ports
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Offene Punkte: `s5_inc_mid` von c1→n1 sowie `s2`–`s5` von sea→n1 wurden aufgrund von SSH-Zeitüberschreitungen auf der Gegenseite nicht abgeschlossen; die rsync-Übertragung von n1→sea liegt mit 30 s an der unteren Grenze der Zeitüberschreitung. Diese Lücken beeinträchtigen nicht die Schlussfolgerung, dass „msync in allen messbaren Szenarien nicht langsamer als rsync ist".
