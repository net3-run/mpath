# Machine à états du terminal, synchronisation d'état et prédiction locale

`bbb-term` est un moteur terminal sans surcoût d'exécution ni I/O externe, composé d'un analyseur VT500/xterm/OSC, d'un algorithme de diff d'écran, d'un protocole de synchronisation d'état (SSP) et d'une prédiction adaptative des frappes, utilisant [autozstd](https://crates.io/crates/autozstd) et [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) pour le codage compressé.

Le côté serveur analyse la sortie du terminal en état de grille et ne transmet que des instantanés différentiels d'écran ; le client parvient à converger vers une image cohérente même en cas de perte de paquets, de roaming ou de réseau à forte latence.

## Performance

${ ./bench/overview.md }

## Utilisation et interface

```rust
//! Démonstration de `SspHost`, synchronisation par fragments vers `SspClient`, diff d'écran et prédiction locale des entrées.

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // Le client met en file les frappes et effectue immédiatement une prédiction adaptative de réaffichage sur la couche locale d'écran
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Le PTY distant réaffiche les caractères, emballe les fragments d'état SSP compressés
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Le client réassemble les fragments d'état et converge les prédictions locales confirmées
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // Encode les trames d'état incrémentielles et les rejoue localement, puis génère des séquences de contrôle ANSI pour rafraîchir le terminal
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### Analyse du terminal et grille d'écran

- `VtParser::feed` : scanne les segments ASCII de caractères imprimables consécutifs ainsi que les séquences CSI / OSC / SGR / DECRQM / protocole clavier Kitty / style de curseur `DECSCUSR` et met à jour `Screen` ; gère le jeu de caractères DEC tabulateur, le mode d'insertion `IRM`, les positions de tabulation personnalisées, le clampage des bornes `CUU`/`CUD` dans la zone de défilement, ainsi que les modes `?5` inverse, `?1007` écran alterné et `?1048` sauvegarde de curseur.
- `Screen` : maintient les tampons principal et de secours ainsi que la zone de défilement ; chaque `Cell` fait 8 octets, les couleurs sont stockées dans une `StyleTable` partagée par écran, un écran 200×60 représente environ 96 KiB.
- Clusters de graphèmes : les diacritiques combinantes, `U+200D` lien zéro largeur, `U+FE0F` sélecteur de variante et les drapeaux de région restent intacts lors de l'analyse, de la quantification différentielle et du rendu ANSI ; les lignes de texte pur n'alloquent pas de mémoire supplémentaire.

### Diff d'état et rendu des séquences terminales

- `encode_diff_to_vec` / `decode_apply_diff` : codage-décodage des trames incrémentielles à base de zones sales au niveau de la ligne et d'indications de défilement minimales.
- `render_ansi` : écrit directement dans `Vec<u8>`, n'émet que le positionnement de curseur minimal, les changements de couleur, les effacements locaux et les séquences de répétition de caractères `REP` ; `DECSCNM` inverse et `?1007` écran alterné sont synchronisés vers le terminal hôte en fonction des changements de mode.

### Protocole de synchronisation d'état et prédiction des entrées

- `SspHost` / `SspClient` : fournit une fenêtre de fusion de 8 ms, des fragments de trames retransmis avec temporisation adaptée à la vitesse de ligne, la convergence par accusé de réception et la synchronisation de la taille du terminal ; pendant la sortie synchrone `DEC 2026`, agrège la trame complète et, en cas de trame perdue, priorise la réémission depuis l'instantané confirmé.
- `PredictionEngine` : prend en charge quatre modes, `Adaptive`, `Always`, `Never` et `Experimental`. L'insertion en ligne et le retour arrière décalent l'ensemble du texte situé après le curseur vers la droite ou la gauche ; les lignes contenant des caractères larges ou des clusters de graphèmes dégénèrent en mode écrasement ; les nouveaux caractères héritent du style de la cellule à gauche, le style réel n'est propagé qu'après confirmation du serveur. Un désaccord n'invalide que cette génération de prédiction et les générations ultérieures ; les champs de mot de passe et autres scénarios sans réafficha ge ne sont jamais confirmés ; avant confirmation, la prédiction n'est pas désactivée (hystérésis), et en cas de non-confirmation prolongée, un soulignement signale la latence. `StatusBanner` peut rendre une bannière de reconnexion et d'alerte réseau faible.

## Détails des benchmarks de performance

${ ./bench/detail.md }
