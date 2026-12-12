### Collegamenti unidirezionali sulla rete pubblica

Eseguire test a coppie su tutti i collegamenti unidirezionali tra host pubblici direttamente raggiungibili: ogni collegamento viene configurato separatamente, quindi vengono eseguiti al massimo 5 scenari in sequenza, per evitare distorsioni dovute alla cache quando "la stessa macchina funge sia da client che da server". I collegamenti sono 11 in totale, con 48 scenari validi; le restanti combinazioni non sono state incluse a causa di firewall, NAT o timeout SSH.

Criteri di test: aggregazione UDP su 4 porte, controllo di congestione `highspeed`, `--no-gitignore`; il lato remoto esegue `msync serve --once`, mentre il client esegue `msync push`. `rsync` utilizza `-a` e condivide lo stesso albero di corpus già distribuito utilizzato da `msync`. Il limite massimo di timeout per singola esecuzione è 30 s; un timeout viene registrato come "vittoria per timeout", senza falsificare alcun valore.

#### Panoramica dei collegamenti

| Collegamento | N. scenari | Totale msync | Totale rsync | Accelerazione complessiva | Media geometrica per scenario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Timeout | Vittoria per timeout |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Rapporti di accelerazione per scenario

`s1_xz`: circa 16 MiB di `.tar.xz` non comprimibile; `s2_tar`: circa 18 MiB di `.tar` comprimibile; `s3_small`: circa 2000 file di piccole dimensioni; `s4_inc_tail` / `s5_inc_mid`: aggiunta di un incremento di 64 KiB rispettivamente in coda o a metà di una copia già esistente.

| Collegamento | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Timeout |   Timeout |     Timeout |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Cosa indicano i dati

1. I collegamenti con RTT elevato e perdita di pacchetti rappresentano il campo di battaglia principale. Collegamenti intercontinentali come c1→sea, c2→n1 e c3→n1 si attestano stabilmente su fattori di 2.5–4.7; nella direzione n1→sea tutti e tre gli scenari di rsync vanno in timeout dopo 30 s, mentre msync completa l'esecuzione in 13–15 s. Ciò dimostra che un singolo flusso TCP risulta già inefficace in presenza di un elevato BDP combinato con perdita casuale di pacchetti, mentre l'aggregazione UDP multiporta unita a una stima della banda di tipo BBR riesce ancora a procedere.
2. I benefici si riducono nei collegamenti a basso RTT. Per gli incrementi in coda o a metà su local→sea il fattore è di soli 1.10–1.45; per un singolo file non comprimibile su sea→n1 è 1.16. Quando l'RTT è basso, la pipeline di rsync non è ancora limitata dall'RTT stesso, mentre l'handshake, la creazione del collegamento e la conferma per blocco di msync diventano costi fissi; il collo di bottiglia non è il throughput, ma l'amortizzazione su piccoli carichi di lavoro.
3. Nello scenario con file piccoli, le prestazioni dipendono dall'indice della directory piuttosto che dalla velocità di linea. Per s3_small, sui 9 collegamenti misurabili, il fattore è 1.45–3.53, inferiore rispetto alla maggior parte dei file grandi sullo stesso collegamento; la suddivisione in blocchi, il calcolo dei digest e la scrittura file per file di 2000 elementi occupano una quota considerevole. Per ulteriori ottimizzazioni, bisognerebbe concentrarsi sulla pipeline di indicizzazione e scrittura, anziché aggiungere altre porte.
4. Gli scenari incrementali restano vincolati dalla "comparazione preventiva dei digest". Anche quando si aggiungono solo 64 KiB, msync deve comunque scansionare l'intero indice; dopo aver ammortizzato tale costo su trasferimenti di file grandi che durano 3–7 s, il fattore di accelerazione è comunque 1.6–3.1, ma il tempo assoluto è ormai dominato dalla scansione dell'indice.

#### Colli di bottiglia e simulazioni

Per isolare il rumore della rete pubblica e riprodurre i colli di bottiglia, si sono iniettati 100 ms di RTT e perdita casuale di pacchetti (1% per ciascuna direzione) tra due namespace di rete sulla stessa macchina, utilizzando `tc netem`:

| Esperimento                                      | Risultato                                                    | Conclusione                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% di perdita, 10 / 16 MSS                       | 1.55 s / 1.46 s                                          | 16 MSS è più veloce del 6% e comunque 1.58 volte più veloce di rsync    |
| 0% di perdita, 20 / 32 MSS                       | 1.41 s / 1.34 s                                          | Su un collegamento privo di problemi è più veloce, ma si vedano i due casi seguenti            |
| 32 MSS + black hole di percorso                  | Fallback PMTUD 0.26 s → circa 3 s                          | Dopo aver aggiunto un ping di conferma per i piccoli pacchetti, il tempo torna a 0.26 s     |
| ≥ 24 MSS + multi-path da 128 KiB                 | Il test hio a quattro percorsi fallisce                          | I piccoli trasferimenti si concentrano su un unico percorso; sopra i 24 MSS non viene utilizzato |
| 1% di perdita, 10 / 16 / 20 MSS                  | 1.64 / 1.53 / 1.50 s                                     | 16 MSS è più veloce del 7%                          |
| 5% di perdita, 10 / 16 / 20 MSS                  | 1.82 / 1.68 / 1.97 s                                     | Su 20 MSS si verificano perdite a raffica; 16 MSS risulta il più stabile      |
| 0% di perdita, rsync sullo stesso collegamento    | 2.31 s                                                   | 16 MSS è più veloce di 1.58 volte                     |
| 1% di perdita di pacchetti, rsync sulla stessa connessione                        | 2.78 s                                                   | 16 MSS, 1.82 volte più veloce                     |
| 1% di perdita di pacchetti, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | In caso di perdita di pacchetti, solo `highspeed` è utilizzabile           |
| 5% di perdita di pacchetti, 1 / 2 / 4 porte                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4 porte: risultato migliore; 1 porta è già più lenta di rsync (3.64 s) |
| 1% di perdita di pacchetti, 4 / 8 porte                          | 1.55 s / 1.62 s                                          | 8 porte: nessun miglioramento, si mantiene il risultato di 4 porte             |
| 1% di perdita di pacchetti, pacchetti di parità FEC 0 / 1 / 2                | 1.64 s / 3.50 s / 2.50 s; dati online 16.7 / 30.5 / 49.7 MB | FEC non offre

Di conseguenza sono state implementate due modifiche complementari:

- Quando `PmtudState` rileva 3 perdite consecutive di pacchetti grandi e non ci sono ACK recenti per pacchetti piccoli, invia attivamente un Ping di dimensione inferiore all'MTU; alla ricezione di un Pong contrassegna il percorso come “raggiungibile per pacchetti piccoli”, così il buco nero esegue un fallback rapido senza più dipendere dal traffico di pacchetti piccoli a livello applicativo. Prima della correzione, 32 MSS portavano il fallback di `mixed_traffic_blackhole` da 0,26 s a circa 3 s; dopo la correzione si torna a 0,26 s e anche `general_loss` non genera più falsi positivi.
- La sessione di sincronizzazione di `msync` usa 16 MSS, mentre la libreria `mpath-core` mantiene comunque IW10 come impostazione predefinita, per non influire sui chiamanti non sincroni. Con 20 MSS si è più veloci allo 0% di perdita (1,41 s), ma con il 5% di perdita si degrada a 1,97 s; oltre 24 MSS una trasmissione da 128 KiB viene concentrata su un unico percorso. Con 16 MSS si è più veloci rispettivamente del 6%/7%/8% con perdite dello 0/1/5%, e i quattro percorsi restano usati in modo uniforme.

Anche FEC viene scartato: con l'1% di perdita, 1/2 pacchetti di parità aumentano i byte sulla rete di 1,8/3,0 volte, e il tempo di completamento passa invece da 1,64 s a 3,50/2,50 s; nel codice attuale non esiste un intervallo di applicabilità stabile, pertanto non viene incluso nel parametro `--fec-parity`, per evitare usi impropri.

Conclusione finale: `highspeed` + 4 porte + 16 MSS è attualmente la combinazione più stabile; finestre iniziali più grandi sono vantaggiose solo su collegamenti puliti, ma degradano in presenza di perdite o di piccole trasmissioni su più percorsi. In questo ciclo sono state implementate la riproducibilità dei benchmark (un'unica distribuzione per eseguire l'intera matrice, isolamento dei guasti per singolo collegamento, persistenza parziale dei risultati, retry del daemon rsync) e la conferma dei pacchetti piccoli PMTUD; il parametro FEC non è stato incluso.

#### Collegamenti reali A/B

Sui collegamenti pubblici, con lo stesso file non comprimibile da 15,13 MiB, sono stati eseguiti alternativamente client da 10 MSS e 16 MSS, 5 round per gruppo, mantenendo la stessa versione del server, prendendo `elapsed_ms` del motore di sincronizzazione:

| Collegamento   | Mediana 10 MSS | Mediana 16 MSS | Media geometrica appaiata | Vittorie |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Le perdite misurate sui due collegamenti sono rispettivamente del 9–27% e del 5–12%, molto superiori all'1% della simulazione; tuttavia 16 MSS resta più veloce in 4 round su 5, il che mostra che il vantaggio non è esclusivo dei collegamenti puliti. In ogni gruppo c'è stato un round di fallback, dovuto a fluttuazioni della rete pubblica, senza una tendenza continua.

#### A/B della direzione di pull n1→c1 (2026-11)

Per evitare distorsioni di direzione dovute alla misurazione del solo `push`, è stato eseguito anche un confronto di pull con `msync pull` e il daemon `rsync` sulla stessa coppia di host pubblici. Il server n1 contiene 132 MiB di dati (128 MiB di `rand.bin` non comprimibile + 1000 piccoli file da 4 KiB); il client c1 svuota la directory di destinazione a ogni round e ripete il pull. msync usa 4 porte UDP, rsync una singola connessione TCP. Ogni gruppo è stato eseguito alternativamente per 3 round, prendendo la mediana; il tempo include l'avvio del processo e la scrittura su disco.

| Scenario                   | Mediana msync | Mediana rsync |  Accelerazione |           Byte su rete msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Completo 132 MiB           |    4846 ms |   14611 ms | 3,02x |                 138,5 MB |
| Solo 1000 file piccoli       |     953 ms |    9381 ms | 9,84x |                   4,2 MB |
| Copia già presente, modifica remota di 1 MiB |    1078 ms |    9860 ms | 9,15x | 1,86 MB (132,4 MB riutilizzati) |

Tre osservazioni:

1. Il pull completo di file grandi si stabilizza intorno a 3 volte; i tre round sono stati rispettivamente 5129 / 4690 / 4846 ms, mentre rsync 13325 / 14611 / 15105 ms, senza che un singolo round anomalo abbia dominato la conclusione.
2. Il vantaggio sui file piccoli deriva dall'apertura del collegamento e dall'indicizzazione in batch: il daemon rsync deve ogni volta rieseguire l'enumerazione e negoziare file per file, mentre msync scarica l'intero albero di directory con una sola sessione; 953 ms sono già vicini al limite inferiore della scansione della directory locale e delle 1000 operazioni `rename`.
3. Un incremento di 1 MiB trasmette solo 1,86 MB di byte sulla rete, con `reused_bytes=132414144`, il che dimostra che il riutilizzo CDC è efficace; sebbene anche rsync trasmetta solo i blocchi differenziali, deve comunque eseguire un checksum rolling su 128 MiB, e i 9,5 s sono spesi principalmente dalla CPU locale. Il primo round, 1574 ms, è superiore ai due successivi, 1078 / 1048 ms, per il costo della prima ricostruzione dell'indice dei blocchi; in regime stazionario vanno considerati gli ultimi due round.

#### Riproduzione

```bash
# Matrice orientata multi-host (una sola distribuzione; i collegamenti falliti vengono saltati e i risultati parziali conservati)
bun msync/bench/run_matrix.js

# Simulazione netns standalone: RTT 100 ms, perdita pacchetti 1%, 4 porte
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Elementi incompleti: `s5_inc_mid` da c1→n1 e `s2`–`s5` da sea→n1 non sono stati completati a causa di timeout SSH lato peer; il rsync da n1→sea rappresenta il limite inferiore di 30 s. Le lacune sopra indicate non compromettono la conclusione secondo cui "msync non è mai più lento di rsync in tutti gli scenari misurabili".
