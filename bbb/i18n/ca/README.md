# Terminal multiprat amb xarxes dèbils en diversos sistemes

`bbb` és una eina de terminal interactiu i d'execució d'ordres en una línia per a xarxes dèbils en diversos sistemes. Utilitza [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) per completar el llançament del pla de control SSH i iniciar automàticament sessions remotes; mitjançant [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) assaja simultàniament el trencament UDP en quatre canals (IPv4 / IPv6 de la xarxa pública, xarxa de cobertura i LAN) i l'agregació TCP compartida; i [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) proporciona la sincronització d'estat, la transmissió transparent del model del cursor i la predicció local de tecleig.

Totes les sessions comparteixen el mateix pool de ports del procés de fons. Després d'un canvi entre Wi-Fi i xarxa cel·lular o d'una interrupció temporal de la xarxa, es torna a trencar el parell automàticament i es restaura la sessió original, sense necessitat de tancar el terminal remot ni de recarregar `tmux`.

## Comparació de rendiment

${ ./bench/overview.md }

## Instal·lació

Executeu `bbb` a les dues bandes simultàniament. Després de compilar-lo en aquest repositori, podeu configurar-ne la distribució segons `~/.config/action`, o bé compilar-lo localment:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Ús

La sintaxi de l'inici de sessió interactiu i de les ordres en una línia és la mateixa que la de `ssh`; quan es troben TTY i comandes remotes, s'assigna o s'omet el PTY automàticament segons les convencions de SSH.

```bash
# Inici de sessió interactiu en un terminal remot
bbb user@host

# Execució remota d'una ordre en una línia (sense assignar PTY)
bbb user@host ls -la

# Assignació forçosa d'un PTY per entrar en un programa remot interactiu
bbb -t user@host tmux attach

# Connexió directa a un port de fons conegut i a un UUID de sessió, sense passar per SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Reinici del procés de fons remot (s'executa després d'actualitzar el bbb remot)
bbb --restart user@host

# Només reinicia el procés de fons local
bbb --restart

# Consulta l'estat del procés, les connexions i el trencament de parells del bbb local
bbb --status

# Mostra simultàniament l'estat de l'amfitrió remot (obtingut via SSH com a instantània)
bbb --status user@host

# Sortida llegible per maquinari
bbb --status --json
```

Quan el protocol de llançament del client i del `bbb` remot no són coherents, es notifica directament la incompatibilitat de versió durant la fase de llançament, sense degradació silents. Després d'actualitzar els binaris de les dues bandes, utilitzeu `bbb --restart user@host` perquè el procés de fons remot utilitzi el nou binari; el reinici acabarà amb les sessions en curs d'aquell procés de fons.

### Paràmetres de la línia d'ordres

- `-t`, `--tty`: força l'assignació d'un pseudoterminal fins i tot si s'ha especificat una comanda remota.
- `-T`, `--no-tty`: desactiva l'assignació de pseudoterminal; no es pot combinar amb `-t`.
- `-p`, `--port <PORT>`: substitueix el port SSH remot.
- `-i`, `--identity <PATH>`: especifica el camí de la clau privada SSH.
- `--ssh-host-key <POLICY>`: política de la clau d'amfitrió SSH; opcions: `strict`, `accept-new` (predeterminat), `no`.
- `--remote-bin <BIN>`: nom del fitxer executable de `bbb` que es llança remotament via SSH; per defecte, `bbb`.
- `--predict <MODE>`: predicció local d'eco; opcions: `always` (predeterminat), `adaptive`, `never`, `experimental`.
- `--ports <N>`: nombre de ports UDP vinculats en paral·lel per a cada família d'adreces; interval `1..=8`; per defecte, `4`.
- `--tcp-only`: desactiva el trencament de parells UDP i utilitza directament el canal TCP compartit.
- `--timeout <SEC>`: segons durant els quals es manté el PTY de la sessió remota després de zero batuts i zero paquets d'interacció; per defecte, `86400`; amb `0` no es recull.
- `--daemon-idle <SEC>`: segons durant els quals el procés de fons roman actiu després que el nombre de sessions arribi a zero, abans de tancar-se i eliminar els socquets; per defecte, `60`; amb `0` roman permanentment.
- `--sock <PATH>`: substitueix el camí del socquet Unix del procés de fons a nivell d'usuari local.
- `--restart`: reinicia el procés de fons a nivell d'usuari; amb `[user@]host` el reinicia alesh amfitrió mitjançant SSH, i sense argument, reinicia el local.
- `--direct <ADDR>`: connecta directament al punt final UDP/TCP del procés de fons en execució, sense passar per SSH.
- `--uuid <HEX>`: clau de sessió de 32 hexadecimals que s'usa amb `--direct`.
- `--status`: mostra l'estat del procés de fons i les sessions locals; amb `[user@]host` també mostra l'estat remot.
- `--json`: emet el resultat de `--status` o `--ls` en format JSON.
- `--daemon`: inicia explícitament en mode de procés de fons amb port compartit.
- `--serve-session`: executa el llançament de mocdols `MPCTL1` a través de l'entrada/sortida estàndard i confia la sessió individual al procés de fons a nivell d'usuari.
- `--ls`: llista les sessions actives del procés de fons a nivell d'usuari local.
- `--attach <ID>`: reconnecta al PTY d'una sessió activa local i sincronitza la pantalla sencera des del mocdol 0; en un TTY podeu utilitzar `Ctrl-^ d` per mantenir la sessió remota i desconnectar-vos, o `Ctrl-^ .` per tallar la connexió.
- `--kill <ID>`: interromp la sessió activa amb l'ID especificat en 32 hexadecimals.

### Visualització de l'estat

`bbb --status` llegeix les instantànies versionades que cada procés escriu al directori d'execució, per defecte `<socket 目录>/bbb-stat/<pid>.stat`, actualitzades cada segon, i es netegen quan el procés surt o perd el contacte després de 30 segons. Per tant:

- `--status` no introdueix nous missatges IPC amb el procés de fons, de manera que no existeix acoblament de versió de protocol;
- l'estat es pot llegir fins i tot quan el procés de fons està bloquejat o abans que la xarxa es recuperi;
- la mida de l'instantània té un límit fix: la taula de camins compta com a màxim 32 entrades i no creix linealment amb el nombre de camins.

La sortida es divideix en tres seccions: `daemon` llista els ports d'escolta, el nombre de sessions i la política de sortida en inactivitat; `client` llista l'extrem remot, la durada de la sessió, l'etapa, l'rtt/pèrdua de paquets, el total d'enviats i rebuts i el nombre de camins; `paths` llista per slot el tipus de via, l'estat, l'rtt, la pèrdua, la finestra, els paquets en curs, el total d'enviats i rebuts i les adreces local i remota. En un terminal es colorea segons l'estat; en un no terminal o amb `--json` s'emet text pla o JSON.

### Recuperació en xarxes dèbils

La recuperació està activada per defecte, sense necessitat de configuració. Quan el client roman en silenci durant 600 ms es considera perdut el contacte i es recupera segons l'ordre següent:

1. Reiniciar el trencament de parells amb la darrera adreça candidata coneguda (UDP, pressupost de 2,5 s);
2. Simultàniament, connectar directament al port TCP compartit de l'altre extrem; guanya el primer que hi aconsegueixi;
3. Si tots dos fallen, relançar via SSH: iniciar `--serve-session` al remot, intercanviar les últimes dades de trencament de parells de les dues bandes, que el servidor torni a fer el trencament cap a la nova adreça del client, i afegir la nova connexió en calent a la mateixa sessió mpath (el uuid no canvia; el PTY remot i l'estat dels fluxos es conserven).

El criteri per determinar la pèrdua de contacte són els paquets rebuts pel client. Per evitar que una sessió inactiva es consideri erròniament perduda, el procés de fons envia cada segon, quan està inactiu, una sincronització d'estat forçosa (PTY) o un batut de 2 bytes (exec) i respon immediatament a cada batut del client; només quan hi ha silenci bidireccional real s'activa la recuperació. El pas 3 depèn d'aquesta connexió TCP sortant ordinària per SSH per renegociar adreces candidates; el servidor fa idempotent el `CreateSession` amb el mateix uuid i només reinicia el trencament, no reconstrueix la sessió. El pressupost total per a un intent de recuperació és de 60 s; en cas d'error, es reinicia amb reintent exponencial de 2/3/5/8/10 s.

Quan la sessió del servidor ja no existeix (per exemple, el `--timeout` remot ha caducat o el procés de fons s'ha reiniciat), el relançament crea una sessió nova i el `conv_id` de la connexió antiga ja no coincideix, de manera que la recuperació falla; aleshores cal utilitzar `bbb --restart user@host` per netejar-ho i tornar a connectar.

Interruptors de diagnosi (no s'han d'establir en un ús normal): `BBB_ROAM_TEST_SEC=<segons>` força una recuperació quan la sessió arriba a aquell nombre de segons; `BBB_ROAM_TEST_SSH_ONLY=1` omés els dos primers passos i només fa el relançament per SSH.

### Processos de fons i seguretat

- El directori de socquets es normalitza i es valida la propietat i els permisos `0700`; el mateix socquet té permisos `0600`.
- Abans del primer paquet, es bloquegen els clients amb un UID diferent mitjançant `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- El procés de fons només reprends els socquets obsolets que coincideixen exactament amb la via de `--sock` de la línia d'ordres i on l'extrem remot ha sortit o no respon.
- A Linux s'usa `pidfd_open` + `pidfd_send_signal`; en la resta de sistemes Unix es revalida la identitat en segon pla, eliminant la TOCTOU derivada de la reutilització de PIDs.
- L'entrada del PTY, l'entrada estàndard d'exec (Unix) i la cua de sortida del procés de fons tenen tots un límit de retroalimentació de 4 MiB, per evitar bloquejos o saturar tot el sistema.

## Detall de l'avaluació de rendiment

${ ./bench/detail.md }
