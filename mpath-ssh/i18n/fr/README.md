# Transmission de la surface de contrôle à distance

`mpath-ssh` implémente directement la pile de protocoles SSHv2 sur le runtime asynchrone `hio`, sans dépendre d'un sous-processus `ssh` externe ni de `tokio`. Il peut démarrer le serveur à distance et transmettre les signaux de contrôle de [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) via les entrées et sorties standard.

Prend en charge l'échange de clés `curve25519-sha256`, le chiffrement d'authentification `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` et `aes128-gcm@openssh.com`, la configuration OpenSSH et la vérification des hôtes dans `known_hosts`, ainsi que l'authentification par `ssh-agent`, fichiers de clés et mot de passe.

## Utilisation et interfaces

```rust
//! Démonstration de l'analyse de la cible distante, de la lecture des règles de configuration OpenSSH, de l'échappement des commandes distantes et de l'initialisation de `SshTarget`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshTarget, parse_remote_spec, parse_ssh_config,
  shell_quote,
};

fn main() -> aok::Result<()> {
  let spec = parse_remote_spec("deploy@edge.example.com:/data/assets");
  let RemoteSpec::Remote {
    user,
    host,
    port,
    path,
  } = spec
  else {
    return Err(aok::anyhow!("expected remote SSH spec"));
  };

  let config_txt = "\
Host edge.example.com
  HostName 203.0.113.10
  User ops
  Port 2222
  StrictHostKeyChecking accept-new
";
  let rule_li = parse_ssh_config(config_txt);
  let target = SshTarget::resolve_with_rules(
    &host,
    user.as_deref(),
    port,
    None,
    Some(HostKeyPolicy::AcceptNew),
    &rule_li,
  );
  assert_eq!(target.user, "deploy");
  assert_eq!(target.hostname, "203.0.113.10");
  assert_eq!(target.port, 2222);

  let _auth = SshAuthConfig::default();
  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  println!("target={} remote_cmd={}", target.hostname, remote_cmd);
  aok::OK
}
```

### Analyse de la cible distante

`parse_remote_spec` analyse les formats `user@host:path`, `[ipv6]:path` et `ssh://`. `SshTarget` combine le fichier `~/.ssh/config` (y compris `ProxyJump` et `RequestTTY`) et les paramètres de remplacement en ligne de commande pour générer la cible de connexion finale.

### Client SSH et canal d'exécution

`SshClient` effectue le handshake de transmission via un flux TCP asynchrone `hio` et prend en charge l'authentification par fichier de clé, `ssh-agent` ou mot de passe (la sortie `Debug` de `SshAuthConfig` masque intégralement les données sensibles ; les matériaux de clé AEAD, `Poly1305` et `PadRng` sont effacés lors de la destruction de la session).

`SshExecChannel` ouvre un canal d'exécution distant sur une seule connexion et lit/écrit bidirectionnellement les flux standard par fenêtres d'octets ; il prend en charge les sauts multiples itératifs via `ProxyJump` (profondeur maximale de 8) ainsi que la rotation proactive des clés KEX côté client, déclenchée par le nombre d'octets transférés ou la durée. En mode strict-KEX, les numéros de séquence sont réinitialisés et les tâches en attente sont réveillées. L'activation de la fonctionnalité `test-util` permet d'exporter un substitut de test réutilisable `MockSshServer`.

### Canal de contrôle

- `SshControlChannel` : établit un `ControlChannel` sur un `SshExecChannel` déjà authentifié, lit la trame préfixe `MPCTL1\n` et envoie/récepte des messages de contrôle [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) précédés de leur longueur ; si le fichier exécutable est absent à distance (code de sortie 127), il renvoie une erreur d'installation.
- `StdioControlChannel` : implémentation côté serveur, qui échange via des pipes d'entrée/sortie standard des messages de contrôle [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) préfixés par une longueur de 4 octets en big-endian.

### Politique de clés d'hôte

`HostKeyPolicy` contrôle le comportement de vérification des signatures de `~/.ssh/known_hosts` : `Strict` impose une correspondance stricte, `AcceptNew` fait confiance lors de la première connexion et ajoute l'hôte au fichier, `Insecure` ignore la vérification.
