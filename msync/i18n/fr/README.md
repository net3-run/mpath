# Synchronisation incrémentielle de fichiers sur plusieurs chemins

`msync` est un outil en ligne de commande de synchronisation incrémentielle conçu pour les environnements à haute latence, avec pertes de paquets aléatoires et distribution de répertoires à travers différents réseaux. Il peut également être utilisé en tant que bibliothèque intégrable.

Il établit un canal de contrôle via [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) et lance automatiquement le récepteur à distance. La transmission s'effectue simultanément sur quatre canaux, traversant les réseaux publics double pile et les réseaux de recouvrement. En cas d'échec de l'établissement des canaux, il bascule sur l'agrégation TCP multiplexée de [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) et utilise DPLPMTUD pour sonder de manière adaptative la MTU du chemin.

Le plan de données utilise le découpage de contenu FastCDC, la comparaison de résumés par intervalles, la poussée incrémentielle directe en zéro RTT et un flux de trames `Bytes` sans copie. La transmission transparente en `zstd` s'adapte au débit réel de la ligne. L'index des répertoires est une table plate triée enrichie de résumés de préfixes. Le découpage des gros fichiers, le hachage racine BLAKE3 et les résumés de blocs sont tous calculés lors d'une seule passe de lecture du disque.

## Comparaison des performances

${ ./bench/overview.md }

## Installation

Le client et le récepteur distant doivent tous deux avoir `msync` installé. Si le récepteur distant ne l'est pas, la ligne de commande renvoie le code de sortie `127` ainsi qu'une invite d'installation :

```bash
cargo install msync
```

Lorsqu'il est intégré uniquement en tant que bibliothèque de synchronisation incrémentielle asynchrone, il est possible de désactiver la fonctionnalité `cli` par défaut dans `Cargo.toml` (`default-features = false`).

## Utilisation

La syntaxe des paramètres positionnels est identique à celle des outils courants de synchronisation de répertoires. Après la première création du canal de contrôle via SSH, l'établissement des canaux et la transmission simultanée s'effectuent automatiquement :

```bash
# Poussez un répertoire local vers le distant
msync -avz ./src user@host:/srv/assets

# Aperçu du plan incrémentiel, en excluant les journaux et les fichiers temporaires
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Récupérez depuis le répertoire distant vers le local
msync -avz user@host:/srv/assets ./dst
```

Le mode connexion directe fait écouter plusieurs ports UDP à distance. Le client n'a besoin que d'une adresse d'entrée ; lors de la phase de poignée de main, la connexion s'étend automatiquement à tous les ports :

```bash
# Écoute à distance ; :0 fait attribuer un port par le système et le maintient fixe entre les sessions
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Poussez, récupérez ou synchronisez dans les deux sens
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Sondez le type de NAT local ainsi que les adresses candidates des réseaux double pile et de recouvrement
msync probe
msync probe --json
```

### Bibliothèque intégrable

```rust
//! Démonstration d'une synchronisation de récupération en boucle locale dans un environnement d'exécution `hio` monothread, à l'aide de `StandaloneSecretAuth`, `bind_listener`, `serve_conn` et `run_pull`.

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## Sécurité

Les modes UDP/TCP en connexion directe exigent la fourniture d'une clé partagée (`--secret` ou `--secret-file`). En son absence, une erreur est immédiatement renvoyée sans bascule sur la valeur par défaut intégrée. Seul le test local autorise l'utilisation de `--insecure-dev-secret`. Si un appel à la bibliothèque ne définit pas `SyncConfig::session_key`, une alerte est émise et la clé de développement publique est utilisée ; en environnement de production, il est impératif de la transmettre explicitement.

Le plan de données est chiffré à l'aide d'un AES-256-GCM directionnel, dérivé de la clé de session, avec vérification par paquet et protection contre les rejeux. Toute trame de contrôle altérée ou falsifiée est rejetée dès la phase de déchiffrement. Les clés sont masquées dans les sorties `Debug` et effacées lors de la libération.

L'analyse des chemins de stockage s'ancre sur le descripteur de fichier du répertoire racine synchronisé : sous Linux, `openat2(RESOLVE_BENEETH | RESOLVE_NO_SYMLINKS)` est privilégié ; sur les autres systèmes Unix, la vérification `O_NOFOLLOW` est appliquée à chaque niveau pour empêcher toute échappement par liens symboliques. Une fenêtre de substitution concurrente subsiste entre cette vérification et l'ouverture ultérieure du chemin. Pour éliminer complètement le risque TOCTOU, les opérations de lecture/écriture sur disque devront être remplacées par des opérations relatives entièrement basées sur les descripteurs de fichiers ; il s'agit d'une évolution à prévoir.

## Cache d'état

Le répertoire `.msync/` situé dans le répertoire racine synchronisé conserve l'index des blocs et la référence de synchronisation, permettant d'ignorer les fichiers inchangés. Les fichiers d'état comportent une queue de contrôle de 16 octets ; après écriture, ils sont synchronisés sur le disque et le répertoire parent est actualisé. Un cache corrompu ou tronqué par une coupure d'alimentation est abandonné au chargement et reconstruit comme lors d'une première synchronisation.

Une seule session d'écriture est autorisée simultanément dans un même répertoire : `.msync/state.lock` est réservé via `File::try_lock`, et tout second processus d'écriture échoue immédiatement. Le mode de simulation ne crée pas ce répertoire.

## Paramètres

### Paramètres généraux

- `-a`, `--archive` : préréglage de synchronisation en mode archivage, marqueur de compatibilité qui active la récursion dans les répertoires.
- `-r`, `--recursive` : analyse récursive des répertoires (activé par défaut).
- `-z` : Active le préréglage de compression des transferts avec `zstd`.
- `-v`, `--verbose` : Affiche les détails statistiques du transfert.
- `-q`, `--quiet` : Supprime les sorties non liées aux erreurs.
- `-P`, `--progress` : Affiche les données de télémétrie sur l'avancement du transfert.
- `-n`, `--dry-run` : Simule le plan de synchronisation sans écrire ni supprimer de fichiers sur le disque.
- `--stall-timeout <SECS>` : Interrompt si aucun octet incrémental n'est reçu ou écrit sur le disque pendant le nombre de secondes spécifié (par défaut `60`, `0` pour désactiver).
- `--exclude <PATTERN>` : Exclut des chemins selon un motif de type joker, spécification répétable.
- `--subdir <PATH>` : Limite le périmètre de synchronisation à un sous-répertoire relatif.
- `--no-gitignore` : Ne lit pas le fichier `.gitignore`.
- `--ignore-file <PATH>` : Spécifie un fichier personnalisé de règles d'ignorance.
- `--delete` : Propage les suppressions à la destination.
- `--conflict <POLICY>` : Politique de résolution des conflits, avec les options `newest` (par défaut) ou `keep-both`.
- `--watch` : Surveille en continu les modifications du système de fichiers et effectue une synchronisation incrémentale.

### Transfert et connexion

- `-p`, `--ssh-port <PORT>` : Remplace le port de connexion SSH.
- `-i`, `--identity <KEY_PATH>` : Spécifie une clé privée SSH, spécification répétable.
- `--remote-bin <BIN>` : Chemin vers `msync` à exécuter côté distant, par défaut `msync`.
- `--strict-host-key <POLICY>` : Politique de clés d'hôte SSH, avec les options `accept-new` (par défaut), `strict`, `insecure`.
- `--tcp-only` : Ignore le percement UDP et active, via la coordination SSH, l'agrégation de flux TCP multiples [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>` : Nombre de ports UDP simultanés pour l'agrégation, plage `1..=8`, par défaut `4`.
- `--tcp-conns <N>` : Nombre de connexions TCP simultanées en bascule TCP ou avec `--tcp-only`, plage `1..=6`, par défaut `3`, partageant un port d'écoute aléatoire unique.
- `--workers <N>` : Nombre de threads de calcul, `0` pour allocation automatique.
- `--no-pin` : Désactive l'affinité de threads aux cœurs CPU.
- `--cc <MODE>` : mode de contrôle de congestion, options : `highspeed` (par défaut), `smooth`, `balanced`.
- `--compress <LEVEL>` : niveau de compression `zstd`, options : `auto` (par défaut), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Authentification et sortie

- `--secret <TEXT>` : clé partagée pour le mode de connexion directe.
- `--secret-ro` : authentification en lecture seule.
- `--secret-file <PATH>` : lecture de la clé partagée à partir d'un fichier.
- `--insecure-dev-secret` : autorise les clés de développement intégrées, réservé aux tests locaux.
- `--json` : export des données de télémétrie au format JSON.
- `-V`, `--version` : afficher les informations de version.

### Sous-commandes

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>` : écoute du répertoire ; `--once` équivaut à `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]` : envoi d'un répertoire ou d'un fichier unique.
- `pull <PEER> <DST> [REMOTE_SUBDIR]` : récupération vers un répertoire local.
- `sync <LOCAL_DIR> <PEER>` : synchronisation bidirectionnelle.
- `probe` : afficher le profil NAT et des interfaces de la machine locale, utilisable avec `--json`.

## Détails des tests de performance

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Benchmark micro Criterion en solo (macOS arm64) : charge mixte de 64 MiB en passe unique, FastCDC + BLAKE3 ≈ 966 MiB/s ; insertion de 100 000 index plats ≈ 21,1 ms (4,7 M/s).

${ ./bench/detail.md }
