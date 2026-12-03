# Terminale multipiattaforma multi-path per reti a bassa qualità

`bbb` è un terminale interattivo multipiattaforma per reti a bassa qualità e uno strumento di esecuzione di comandi in riga singola. Utilizza [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) per completare il bootstrap del piano di controllo SSH e avviare automaticamente la sessione remota; tramite [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) tenta simultaneamente il hole-punching UDP su quattro canali (IPv4/IPv6 pubblici, overlay e LAN) e l'aggregazione TCP condivisa; [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) fornisce la sincronizzazione dello stato, il pass-through dello stile del cursore e la predizione delle pressioni tasto locali.

Tutte le sessioni condividono la stessa pool di porte del demone di backend. Al passaggio tra Wi-Fi e rete cellulare o dopo una disconnessione temporanea, il hole-punching viene ripetuto automaticamente e la sessione originale viene ripristinata, senza necessità di uscire dal terminale remoto o ricaricare `tmux`.

## Confronto delle prestazioni

${ ./bench/overview.md }

## Installazione

Esecuzione simultanea di `bbb` su entrambi gli endpoint. Dopo la build in questo repository è possibile distribuirlo secondo la configurazione in `~/.config/action`, oppure compilarlo direttamente in locale:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Utilizzo

La sintassi per il login interattivo e per i comandi in riga singola è identica a quella di `ssh`; in presenza di TTY e comandi remoti, l'allocazione o l'omissione della PTY avviene automaticamente secondo le convenzioni SSH.

```bash
# Login interattivo al terminale remoto
bbb user@host

# Esecuzione di un comando remoto in riga singola (senza allocazione PTY)
bbb user@host ls -la

# Allocazione forzata di una PTY per accedere a un programma interattivo remoto
bbb -t user@host tmux attach

# Connessione diretta a una porta del demone nota e a un UUID di sessione, senza SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Riavvio del demone remoto (da eseguire dopo l'aggiornamento di bbb remoto)
bbb --restart user@host

# Riavvio solo del demone locale
bbb --restart

# Visualizzazione dello stato del processo bbb locale, delle connessioni e del hole-punching
bbb --status

# Visualizzazione contemporanea dello stato dell'host remoto (acquisizione di uno snapshot via SSH)
bbb --status user@host

# Output leggibile da macchina
bbb --status --json
```

Se il protocollo di bootstrap tra il client e il `bbb` remoto non è coerente, viene segnalata direttamente la non corrispondenza di versione durante la fase di bootstrap, senza degradazione silenziosa. Dopo l'aggiornamento dei binari su entrambi gli endpoint, utilizzare `bbb --restart user@host` per far passare il demone remoto al nuovo binario; il riavvio terminerà le sessioni in esecuzione su quel demone.

### Parametri della riga di comando

- `-t`, `--tty`: forza l'allocazione di un pseudo-terminale anche se è specificato un comando remoto.
- `-T`, `--no-tty`: disabilita l'allocazione del pseudo-terminale; non può essere usato in combinazione con `-t`.
- `-p`, `--port <PORT>`: sostituisce la porta SSH remota.
- `-i`, `--identity <PATH>`: specifica il percorso della chiave SSH privata.
- `--ssh-host-key <POLICY>`: strategia per le chiavi host SSH; opzioni: `strict`, `accept-new` (default), `no`.
- `--remote-bin <BIN>`: nome dell'eseguibile `bbb` avviato in remoto tramite SSH; default: `bbb`.
- `--predict <MODE>`: predizione del echo locale; opzioni: `always` (default), `adaptive`, `never`, `experimental`.
- `--ports <N>`: numero di porte UDP collegate in parallelo per ciascuna famiglia di indirizzi; intervallo `1..=8`, default `4`.
- `--tcp-only`: disabilita il hole-punching UDP, usando direttamente il canale TCP condiviso.
- `--timeout <SEC>`: secondi dopo i quali, in assenza di heartbeat e pacchetti dati, la PTY della sessione remota viene recuperata; default `86400`, con `0` il recupero è disabilitato.
- `--daemon-idle <SEC>`: secondi dopo i quali, con il numero di sessioni a zero, il demone esce e rimuove il socket; default `60`, con `0` è persistente.
- `--sock <PATH>`: sostituisce il percorso del socket Unix del demone a livello utente locale.
- `--restart`: riavvia il demone a livello utente; con `[user@]host` il riavvio avviene via SSH su quell'host, senza argomento riavvia il demone locale.
- `--direct <ADDR>`: collega direttamente a un endpoint UDP/TCP di un demone in esecuzione, senza SSH.
- `--uuid <HEX>`: chiave di sessione esadecimale da 32 bit, da usare in combinazione con `--direct`.
- `--status`: visualizza lo stato del demone e delle sessioni locali; con `[user@]host` include anche lo stato remoto.
- `--json`: produce l'output di `--status` o `--ls` in formato JSON.
- `--daemon`: avvia esplicitamente in modalità demone di porte condivise in background.
- `--serve-session`: esegue il bootstrap dei frame `MPCTL1` tramite stdin/stdout, delegando una singola sessione al demone a livello utente.
- `--ls`: elenca le sessioni attive nel demone a livello utente locale.
- `--attach <ID>`: riconnette alla PTY di una sessione attiva locale, sincronizzando a schermo intero dal frame 0; su TTY, `Ctrl-^ d` mantiene la sessione remota e si stacca, `Ctrl-^ .` disconnette.
- `--kill <ID>`: termina la sessione attiva con l'ID esadecimale da 32 bit specificato.

### Visualizzazione dello stato

`bbb --status` legge i snapshot versionati scritti da ciascun processo nella directory di runtime, per impostazione predefinita `<socket 目录>/bbb-stat/<pid>.stat`, aggiornati ogni secondo e rimossi dopo 30 secondi dall'uscita del processo o dalla perdita di contatto. Di conseguenza:

- `--status` non introduce nuovi messaggi IPC con il demone, quindi non esiste accoppiamento alla versione del protocollo;
- lo stato resta leggibile anche durante un hang del demone o prima del ripristino della rete;
- La dimensione dello snapshot ha un limite fisso; la tabella dei percorsi è limitata a 32 voci e non cresce linearmente con il numero di percorsi.

L'output si articola in tre sezioni: `daemon` elenca porte in ascolto, sessioni attive e policy di uscita per inattività; `client` elenca peer, durata sessione, fase, rtt/loss, totali TX/RX cumulati e numero di percorsi; `paths` per slot elenca tipo di lane, stato, rtt, loss, finestra, in volo, totali TX/RX cumulati e indirizzi locale/peer. Su terminale i valori sono colorati per stato; in modalità non-terminale o con `--json` l'output è in testo puro o JSON.

### Recupero su reti a bassa qualità

Il recupero è abilitato di default, nessuna configurazione richiesta. Il client dichiara la perdita di contatto dopo 600 ms di silenzio; il ripristino procede nel seguente ordine:

1. Ripetere il hole-punching UDP usando l'ultimo indirizzo candidato noto (budget 2,5 s);
2. In parallelo, tentare la connessione diretta alla porta TCP condivisa del peer; prevale il tentativo che riesce per primo;
3. Se entrambe falliscono, ripetere il bootstrap via SSH: avviare `--serve-session` in remoto, scambiare i più recenti profili di hole-punching di entrambe le parti, il server esegue un nuovo hole-punching verso l'indirizzo aggiornato del client e aggancia la nuova link in modalità hot alla stessa sessione mpath (uuid invariato, PTY remota e stato del flusso conservati).

Il criterio per dichiarare la perdita di contatto è l'assenza di pacchetti ricevuti dal client. Per evitare falsi positivi su sessioni inattive, il demone invia ogni secondo un sync di stato forzato (PTY) o un heartbeat di 2 byte (exec) e risponde immediatamente a ciascun heartbeat del client; solo un silenzio bidirezionale effettivo innesca il recupero. Il passo 3 sfrutta il canale TCP in uscita SSH per rinegoziare gli indirizzi candidati; il server rende `CreateSession` idempotente per lo stesso uuid, eseguendo solo un nuovo hole-punching senza ricreare la sessione. Il budget totale per un singolo tentativo di recupero è di 60 s; in caso di fallimento si ritenta con backoff 2/3/5/8/10 s.

Se la sessione sul server non esiste più (ad es. `--timeout` remoto scaduto o riavvio del demone), il ri-bootstrap creerà una nuova sessione e il `conv_id` della vecchia link non coinciderà, causando il fallimento del recupero; in tal caso, eseguire `bbb --restart user@host` per ripulire e riconnettere.

Interruttori di diagnostica (non impostare in uso normale): `BBB_ROAM_TEST_SEC=<sec>` forza un singolo tentativo di recupero quando la sessione raggiunge il secondo indicato; `BBB_ROAM_TEST_SSH_ONLY=1` salta i primi due passi e utilizza solo il ri-bootstrap via SSH.

### Demone e sicurezza

- Dopo la normalizzazione della directory del socket, si verifica l'ownership e i permessi `0700`; il socket stesso è `0600`.
- Prima del primo pacchetto, i client con UID diverso vengono bloccati tramite `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Il demone assume solo i socket obsoleti il cui percorso corrisponde esattamente a quello di `--sock` sulla riga di comando e per i quali il peer è uscito o non risponde.
- Su Linux si usa `pidfd_open` + `pidfd_send_signal`; sugli altri sistemi Unix la riconferma dell'identità avviene in background, eliminando il TOCTOU dovuto al riuso del PID.
- L'input della PTY, la stdin di exec (Unix) e le code di output del demone hanno tutte un limite di backpressure di 4 MiB, per evitare blocchi o il saturamento dell'intero sistema.

## Dettagli delle valutazioni delle prestazioni

${ ./bench/detail.md }
