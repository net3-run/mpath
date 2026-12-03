# Contrôle de congestion multi-chemins

Fournit un contrôle de congestion sans I/O, sans allocation, sans objet de trait pour chaque chemin logique : en entrée, échantillons d'accusation de réception, de perte et de temporisation ; en sortie, fenêtre, pacing et décision d'envoi. Le temps est transmis par l'appelant sous forme de `Instant` ; le contrôleur ne démarre aucun minuteur.

Plusieurs chemins d'une même connexion disposent chacun d'une instance indépendante. Les quatre algorithmes sont dispatchés statiquement via `match` ; une bascule en place est possible à l'exécution, avec héritage de la fenêtre, du RTT, des octets en cours et de l'état de pacing.

## Comparaison des performances

${ ./bench/overview.md }

## Utilisation et interface

```rust
//! Démonstration : soumission d'échantillons d'accusation de réception et de perte, consommation de décisions d'envoi et bascule en place du mode de contrôle de congestion.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // La couche de transport signale un échantillon d'accusation de réception sur un chemin
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // L'ordonnanceur vérifie si l'envoi est possible et la limite de burst d'un lot
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Bascule en place du mode à l'exécution, en conservant la fenêtre, le RTT, les octets en cours et l'état de pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Un événement de perte provoque le repli de la fenêtre en mode Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // À la bascule suivante, la fenêtre réduite est héritée, sans redémarrage en slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Construction et bascule

`Congestion::new(mode, cfg, now)` crée un contrôleur pour le mode spécifié ; `with_default(cfg, now)` utilise `Highspeed` ; `new_with_tuning` permet en outre de préciser les paramètres du moteur haut débit ; `from_core` restaure depuis un état `CoreState` existant.

`switch_mode(mode, now)` remplace l'algorithme en place et renvoie un `SwitchEvent` contenant l'ancien mode, le nouveau mode et les valeurs héritées de `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight` et `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` servent à interroger ou migrer l'état interne.

### Entrées événementielles

Les champs de `AckSample` incluent `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` et `delivered_time` ; `ack_delay` est déduit de la latence de file. `on_ack` soumet une confirmation unitaire ; `on_ack_with` / `on_ack_rate` permettent d'attacher des échantillons de débit supplémentaires.

Le champ `persistent` de `LossSample` indique qu'un cycle de récupération n'est pas encore résolu. `on_loss` soumet une perte ; `on_loss_detail(sample, repeat_loss)` marque via `repeat_loss` la perte récurrente d'un paquet retransmis (LADR) ; les pertes récurrentes durant la période de refroidissement ne réduisent pas la fenêtre de manière cumulative.

`on_timeout(now)` vide les octets en cours, ramène la fenêtre à sa borne inférieure et relance une sonde. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` traitent les marquages de congestion ECN ; `refund_spurious_loss(byte)` rembourse une perte faussement détectée.

### Enregistrement et interrogation de l'envoi

`on_sent(byte)` enregistre le nombre d'octets transmis à la carte réseau ; `on_sent_at(byte, now)` consigne en plus l'instant d'envoi, utilisé par le calcul de pacing ; `on_overhead_at` enregistre le volume envoyé incluant l'overhead d'en-tête.

`decision(now)` renvoie un `SendDecision` :

- `can_send` : indique si les octets en cours sont inférieurs à la fenêtre.
- `pacing_delay` : durée d'attente avant l'ouverture de la prochaine fenêtre de pacing.
- `cwnd`, `inflight` : fenêtre courante et octets en cours.
- `burst_byte_max` : limite de burst unitaire, prise comme `min(limite configurée, cwnd)` ; en mode `Smooth`, elle est resserrée à 8 KiB. L'appelant doit encore prendre le minimum avec le MTU du chemin et la capacité restante de la file d'envoi.

`pto()` renvoie l'estimation de la temporisation de retransmission, égale à une seconde en l'absence d'échantillon ; `pacing_wait_for(byte, now)` renvoie le délai d'attente nécessaire pour envoyer le nombre d'octets spécifié.

`snapshot()` renvoie un `CongestionSnapshot` contenant `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` et `state`. Les champs `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state` et `loss_ppm` disposent d'accès directs.

### Modes

| Mode        | Principe                                                                                                    | Usage                                     |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estimation du débit et du RTT minimal, rotation par ProbeBw et sonde de réduction de fenêtre ProbeRtt       | Fichiers volumineux, sauvegarde           |
| `Smooth`    | Convergence de la latence de file vers une valeur cible, rafraîchissement périodique du RTT de référence    | Mises à jour en arrière-plan, vidéo, jeux |
| `Balanced`  | Slow start, croissance cubique, repli sur perte conforme à la RFC 9438 (β = 0,7) et période de récupération | Usage général par défaut                  |
| `Fixed`     | Fenêtre et taux de pacing fixes                                                                             | Liaison contrainte, tests déterministes   |

En mode `Highspeed`, le pacing est ajusté en fonction du débit délivré, du gradient de latence de file et de la pente de pertes. Quand la latence de file est inférieure à 10 ms et non croissante, le régime est traité comme des pertes aléatoires : la fenêtre reste inchangée, le pacing est compensé jusqu'à `débit / (1 - taux de perte)`, plafonné à +25 % ; les pertes réelles sont comblées par la retransmission sélective. Dès qu'une troncature par token bucket de l'ISP est détectée, le débit mesuré est verrouillé ; au lever de la limite, une sonde par paliers `2x → 4x → 8x` est effectuée.

En mode `Smooth`, la latence de file est `rtt - min_rtt - ack_delay` ; tant qu'elle reste sous le seuil et que les pertes ne se dégradent pas, la mise à moitié est ignorée. Le RTT de référence est actualisé après une fenêtre de 60 s. La limite de burst unitaire est fixée à 8 KiB.

En mode `Fixed`, l'effet des confirmations et des pertes sur la fenêtre est ignoré ; seuls les statistiques sont mises à jour. Une nouvelle instance utilise le taux fixe de la configuration ; lors d'une bascule à chaud, le taux de pacing en cours est conservé.

### Configuration

| Champ                | Valeur par défaut | Description                            |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 octets     | Fenêtre initiale                       |
| `min_cwnd`           | 2 400 octets      | Borne inférieure de la fenêtre         |
| `max_cwnd`           | 64 MiB            | Borne supérieure de la fenêtre         |
| `pacing_gain_ppm`    | 1 000 000         | Gain de pacing, en parties par million |
| `burst_byte_max`     | 64 KiB            | Limite de burst unitaire               |
| `target_queue_delay` | 10 ms             | Latence de file cible pour `Smooth`    |

En mode `Fixed`, `pacing_gain_ppm` désigne un taux de pacing fixe en octets par seconde, et non un gain. `sanitized()` borne la fenêtre et la latence cible à des valeurs cohérentes.

### Codage-décodage et utilitaires numériques

`CongestionConfig`, `CongestionMode`, `CongestionState` et `CongestionSnapshot` implémentent `Encode` et `Decode` de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` est encodé en microsecondes `u64` ; les modes et états sont encodés en `u8` ; toute valeur d'énumération non définie renvoie une erreur. `SendDecision` et `HighspeedTuning` sont uniquement utilisés localement et n'entrent pas dans le format filaire.

Le module `num` fournit `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, en utilisant l’arithmétique à virgule fixe 64 bits afin d’éviter la division logicielle 128 bits ; le module `time` fournit `micro` ; `MinMax` est un filtre d’extrema à fenêtre glissante en O(1). Lorsque vous devez estimer vous-même la bande passante de livraison, vous pouvez utiliser directement `DeliveryRateEstimator` avec `RateSample`, `PktRateState`.

## Détail des benchmarks de performance

${ ./bench/detail.md }
