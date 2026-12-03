# Terminal multiplateforme multipath pour réseaux dégradés

`bbb` est un terminal interactif et un outil d'exécution de commandes en une ligne, conçu pour les réseaux dégradés sur multiplateforme. Il utilise [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) pour le boot de la couche de contrôle SSH et le démarrage automatique des sessions distantes, [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) pour tenter simultanément le forage UDP sur quatre canaux (IPv4 / IPv6 public, réseau de couverture et LAN) ainsi que l'agrégation TCP partagée, et [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) fournit la synchronisation d'état, le transfert transparent des styles de curseur et la prédiction des frappes locales.

Toutes les sessions partagent le même pool de ports du démon en arrière-plan. Après un basculement Wi-Fi/cellulaire ou une coupure temporaire, le forage est relancé automatiquement et la session d'origine est restaurée, sans avoir à quitter le terminal distant ni recharger `tmux`.

## Comparaison des performances

${ ./bench/overview.md }

## Installation

Exécutez `bbb` simultanément sur les deux extrémités. Vous pouvez configurer la distribution selon `~/.config/action` après compilation dans ce dépôt, ou compiler directement en local :

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Utilisation

La syntaxe de la connexion interactive et des commandes en une ligne est identique à celle de `ssh` ; en présence d'un TTY et d'une commande distante, un PTY est attribué ou omis automatiquement selon les conventions SSH.

```bash
# Connexion interactive à un terminal distant
bbb user@host

# Exécution d'une commande distante en une ligne (sans PTY)
bbb user@host ls -la

# Attribuer un PTY forcé pour entrer dans un programme interactif distant
bbb -t user@host tmux attach

# Connexion directe à un port de démon connu et à un UUID de session, sans passer par SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Redémarrer le démon distant (à exécuter après mise à niveau de bbb distant)
bbb --restart user@host

# Redémarrer uniquement le démon local
bbb --restart

# Afficher les processus bbb locaux, les connexions et l'état du forage
bbb --status

# Afficher simultanément l'état de l'hôte distant (extraction d'un instantané via SSH)
bbb --status user@host

# Sortie lisible par machine
bbb --status --json
```

Si le protocole de boot entre le client et le `bbb` distant est incohérent, une incompatibilité de version est signalée explicitement à la phase de boot, sans rétrogradation silencieuse. Après avoir mis à niveau les binaires des deux extrémités, utilisez `bbb --restart user@host` pour faire basculer le démon distant vers le nouveau binaire ; le redémarrage met fin aux sessions en cours sur ce démon.

### Paramètres de ligne de commande

- `-t`, `--tty` : impose l'attribution d'un pseudo-terminal même si une commande distante est spécifiée.
- `-T`, `--no-tty` : désactive l'attribution d'un pseudo-terminal, incompatible avec `-t`.
- `-p`, `--port <PORT>` : substitue le port SSH distant.
- `-i`, `--identity <PATH>` : spécifie le chemin de la clé privée SSH.
- `--ssh-host-key <POLICY>` : politique de clé SSH hôte, valeurs possibles `strict`, `accept-new` (par défaut), `no`.
- `--remote-bin <BIN>` : nom de l'exécutable `bbb` démarré à distance via SSH, par défaut `bbb`.
- `--predict <MODE>` : prédiction de l'écho local, valeurs possibles `always` (par défaut), `adaptive`, `never`, `experimental`.
- `--ports <N>` : nombre de ports UDP bindés en parallèle par famille d'adresses, plage `1..=8`, par défaut `4`.
- `--tcp-only` : désactive le forage UDP, utilise directement le canal TCP partagé.
- `--timeout <SEC>` : secondes après lesquelles le PTY de la session distante est révoqué en l'absence de tout battement de cœur ou paquet, par défaut `86400`, `0` pour ne pas révoquer.
- `--daemon-idle <SEC>` : secondes avant que le démon ne se termine et ne supprime les sockets lorsque le nombre de sessions passe à zéro, par défaut `60`, `0` pour persister.
- `--sock <PATH>` : substitue le chemin du socket Unix du démon utilisateur local.
- `--restart` : redémarre le démon utilisateur ; avec `[user@]host`, redémarre ce hôte via SSH, sans argument, redémarre la machine locale.
- `--direct <ADDR>` : se connecte directement à l'endpoint UDP/TCP du démon en cours d'exécution, sans passer par SSH.
- `--uuid <HEX>` : clé de session hexadécimale sur 32 bits, à utiliser avec `--direct`.
- `--status` : affiche l'état du démon et des sessions locales ; avec `[user@]host`, affiche également l'état distant.
- `--json` : sort les résultats de `--status` ou `--ls` au format JSON.
- `--daemon` : démarre explicitement en mode démon de ports partagés en arrière-plan.
- `--serve-session` : exécute le boot par trames `MPCTL1` via stdin/stdout, confiant une session unique au démon utilisateur.
- `--ls` : liste les sessions actives dans le démon utilisateur local.
- `--attach <ID>` : se reconnecte au PTY d'une session locale active et resynchronise l'écran en plein écran depuis la trame 0 ; dans un TTY, `Ctrl-^ d` conserve la session distante et se détache, `Ctrl-^ .` se déconnecte.
- `--kill <ID>` : met fin à la session active portant l'ID hexadécimal sur 32 bits spécifié.

### Visualisation de l'état

`bbb --status` lit les instantanés versionnés écrits par chaque processus dans le répertoire d'exécution, par défaut `<socket 目录>/bbb-stat/<pid>.stat`, rafraîchis chaque seconde et purgeés après le retrait du processus ou 30 secondes de perte de contact. Ainsi :

- `--status` n'introduit aucun message IPC supplémentaire avec le démon, donc aucune dépendance de version de protocole ;
- l'état reste lisible même si le démon est figé ou avant la récupération du réseau ;
- la taille des instantanés est bornée, la table des chemins admet au plus 32 entrées, sans gonflement linéaire en fonction du nombre de chemins.

La sortie est organisée en trois sections : `daemon` liste les ports d'écoute, le nombre de sessions et la politique de sortie inactivité ; `client` liste la contrepartie, la durée de session, la phase, rtt/pertes, totaux TX/RX et nombre de chemins ; `paths` liste par slot le type de lane, l'état, le rtt, les pertes, la fenêtre, les données en transit, les totaux TX/RX et les adresses locales/distantes. Dans un terminal, la mise en forme est colorée selon l'état ; en hors terminal ou avec `--json`, la sortie est du texte brut ou du JSON.

### Récupération en réseau dégradé

La récupération est activée par défaut, sans configuration. Le client considère la perte de contact dès 600 ms de silence et procède dans cet ordre :

1. re-forage avec les dernières adresses candidates connues (UDP, budget de 2,5 s) ;
2. connexion directe simultanée au port TCP partagé de la contrepartie, le premier succès l'emporte ;
3. en cas d'échec des deux, re-boot via SSH : démarrage de `--serve-session` distant, échange des derniers profils de forage des deux côtés, le serveur re-perce vers la nouvelle adresse du client, et le nouveau lien est ajouté à chaud à la même session mpath (uuid inchangé, PTY distant et état de flux conservés).

Le critère de perte de contact est le flux de paquets reçu par le client. Pour éviter les faux positifs sur les sessions inactives, le démon envoie impérativement chaque seconde une synchronisation d'état (PTY) ou un battement de 2 octets (exec) et répond instantanément à chaque battement du client ; seul un silence bilatéral réel déclenche la récupération. L'étape 3 s'appuie sur la liaison TCP sortante ordinaire de SSH pour renégocier les adresses candidates ; le `CreateSession` serveur pour un même uuid est idempotent, il ne re-perce pas mais reconstruit la session. Le budget total d'une récupération est de 60 s ; en cas d'échec, nouvelle tentative avec retrait de 2/3/5/8/10 s.

Si la session serveur n'existe plus (par exemple expiration du `--timeout` distant ou redémarrage du démon), le re-boot crée une nouvelle session ; le `conv_id` de l'ancien lien ne correspond plus et la récupération échoue ; dans ce cas, nettoyez avec `bbb --restart user@host` puis reconnectez.

Interrupteurs de diagnostic (ne pas les régler en usage normal) : `BBB_ROAM_TEST_SEC=<secondes>` force une récupération lorsque la session atteint ce nombre de secondes ; `BBB_ROAM_TEST_SSH_ONLY=1` saute les deux premières étapes et ne passe que par le re-boot SSH.

### Démon et sécurité

- Le répertoire des sockets, une fois normalisé, est vérifié pour la propriété et les droits `0700` ; le socket lui-même porte `0600`.
- Avant le premier paquet, les clients d'un UID différent sont interceptés via `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Le démon ne reprend que les sockets obsolètes correspondant exactement à `--sock` de la ligne de commande et au chemin de l'instance, dont la contrepartie s'est terminée ou ne répond plus.
- Sous Linux, `pidfd_open` + `pidfd_send_signal` ; sur les autres Unix, une revérification d'identité en arrière-plan élimine le TOCTOU dû à la réutilisation de PID.
- L'entrée PTY, le stdin d'exec (Unix) et la file de sortie du démon sont plafonnés à 4 Mio en contre-pression, afin d'éviter tout blocage ou effondrement de la machine.

## Détail des benchmarks de performance

${ ./bench/detail.md }
