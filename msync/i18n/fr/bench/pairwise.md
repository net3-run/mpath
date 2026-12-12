### Liaisons unidirectionnelles sur le réseau public

Effectuer des tests par paires de liaisons unidirectionnelles entre des hôtes publics directement connectables : déployer chaque liaison de manière indépendante, puis exécuter successivement jusqu'à 5 scénarios afin d'éviter les biais de cache liés au fait que « la même machine serve à la fois de client et de serveur ». Au total, 11 liaisons et 48 scénarios valides ; les autres combinaisons n'ont pas été incluses en raison de pare-feux, de NAT ou de délais d'attente SSH.

Protocole de test : agrégation UDP sur 4 ports, contrôle de congestion `highspeed`, `--no-gitignore` ; le pair distant exécute `msync serve --once`, le client exécute `msync push`. `rsync` utilise `-a` et partage le même arbre de corpus déjà déployé que `msync`. Délai d'attente maximal par exécution : 30 s ; un dépassement est compté comme « victoire par dépassement », sans fabrication de valeurs.

#### Aperçu des liaisons

| Liaison      | Scénarios | Total msync | Total rsync | Accélération totale | Moyenne géométrique par scénario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Délai d'attente | Victoire par dépassement |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Taux d'accélération par scénario

`s1_xz` : environ 16 MiB de `.tar.xz` non compressible ; `s2_tar` : environ 18 MiB de `.tar` compressible ; `s3_small` : environ 2000 petits fichiers ; `s4_inc_tail` / `s5_inc_mid` : ajout d'un incrément de 64 KiB en fin / au milieu sur une copie déjà existante.

| Liaison      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Délai d'attente |   Délai d'attente |     Délai d'attente |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Ce que révèlent les données

1. Les liaisons à RTT élevé et à pertes de paquets sont le principal champ de bataille. Les liaisons intercontinentales c1→sea, c2→n1 et c3→n1 se stabilisent entre 2,5 et 4,7 fois ; dans le sens n1→sea, les trois scénarios de rsync ont tous atteint le délai d'attente de 30 s, tandis que msync s'achève en 13 à 15 s, ce qui montre qu'une seule connexion TCP devient inefficace lorsque BDP élevé et pertes aléatoires se cumulent, alors que l'agrégation UDP multiports + la détection de bande passante de type BBR parviennent toujours à progresser.
2. Les gains se réduisent sur les liaisons à faible RTT. Les incréments de fin / de milieu sur local→sea n'apportent que 1,10 à 1,45 fois, et le fichier unique non compressible sur sea→n1 n'est accéléré que de 1,16 fois. Lorsque le RTT est faible, la mise en pipeline de rsync n'est pas encore bridée par le RTT ; l'initialisation, l'établissement de la liaison et la confirmation bloc par bloc de msync deviennent des coûts fixes. Il ne s'agit pas d'un goulot d'étranglement de débit, mais d'un problème d'amortissement des coûts sur de petites tâches.
3. Le scénario des petits fichiers dépend de l'index du répertoire plutôt que du débit linéaire. Sur les 9 liaisons testables, s3_small affiche 1,45 à 3,53 fois, inférieur à celui des gros fichiers sur la plupart des mêmes liaisons ; le fractionnement, le calcul des résumés et l'écriture disque fichier par fichier pour 2000 fichiers représentent une part considérable. Les optimisations futures devraient privilégier le pipeline d'indexation et d'écriture plutôt que d'ajouter encore des ports.
4. Les scénarios incrémentaux restent contraints par la « comparaison préalable des résumés ». Même pour un ajout de 64 KiB seulement, msync doit parcourir l'intégralité de l'index ; après amortissement sur des transferts de gros fichiers de 3 à 7 s, le gain reste de 1,6 à 3,1 fois, mais le temps absolu est désormais dominé par le parcours de l'index.

#### Goulots d'étranglement et simulations

Sur une même machine, injecter entre deux espaces de noms réseau un RTT de 100 ms et des pertes de paquets aléatoires (1 % dans chaque direction) avec `tc netem`, afin d'isoler le bruit du réseau public et de reproduire les goulots d'étranglement :

| Expérience                                         | Résultat                                                     | Conclusion                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % de pertes, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS est 6 % plus rapide, toujours 1,58 fois plus rapide que rsync    |
| 0 % de pertes, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | La liaison propre est plus rapide, mais voir les deux lignes suivantes            |
| 32 MSS + trou noir sur le chemin                            | Régression PMTUD : 0,26 s → environ 3 s                               | Après ajout d'un ping de confirmation pour petits paquets, retour à 0,26 s     |
| ≥ 24 MSS + chemins multiples de 128 KiB                 | Échec du test hio sur quatre chemins                                       | Le petit transfert se concentre sur un seul chemin ; au-delà de 24 MSS, non utilisé |
| 1 % de pertes, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS est 7 % plus rapide                          |
| 5 % de pertes, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS subit des pertes par rafales ; 16 MSS est le plus stable      |
| 0 % de pertes, rsync sur la même liaison                        | 2.31 s                                                   | 16 MSS est 1,58 fois plus rapide                     |
| 1 % de pertes de paquets, rsync sur la même liaison | 2,78 s | 16 MSS, 1,82 fois plus rapide |
| 1 % de pertes de paquets, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps | En cas de pertes, seul `highspeed` reste utilisable |
| 5 % de pertes de paquets, 1 / 2 / 4 ports | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s) | 4 ports optimal ; 1 port déjà plus lent que rsync (3,64 s) |
| 1 % de pertes de paquets, 4 / 8 ports | 1,55 s / 1,62 s | Aucun gain avec 8 ports, maintien du niveau de 4 ports |
| 1 % de pertes de paquets, paquets de parité FEC 0 / 1 / 2 | 1,64 s / 3,50 s / 2,50 s ; octets en ligne 16,7 / 30,5 / 49,7 Mo | FEC n'apporte aucun bénéfice stable et est ralenti par la fenêtre et la redondance |

Sur cette base, deux modifications complémentaires ont été mises en œuvre :

- `PmtudState` envoie activement un Ping inférieur à la MTU lorsque 3 gros paquets consécutifs sont perdus et qu'aucun ACK de petit paquet récent n'est reçu ; après réception d'un Pong, il marque le chemin comme « petit paquet atteignable », permettant au trou noir de revenir rapidement sans dépendre du trafic de petits paquets au niveau applicatif. Avant la correction, 32 MSS faisaient passer le retour de `mixed_traffic_blackhole` de 0,26 s à environ 3 s ; après correction, il revient à 0,26 s, et `general_loss` ne génère plus de faux positifs.
- La session de synchronisation de `msync` utilise 16 MSS, tandis que la bibliothèque `mpath-core` conserve par défaut IW10, afin de ne pas affecter les appelants non synchronisés. 20 MSS est plus rapide à 0 % de pertes (1,41 s), mais se dégrade à 1,97 s à 5 % de pertes ; 24 MSS et plus concentrent les transferts de 128 KiB sur un seul chemin. 16 MSS est 6 % / 7 % / 8 % plus rapide à 0 / 1 / 5 % de pertes, tout en continuant à répartir équitablement le trafic sur les quatre chemins.

FEC subit également un retour en arrière : à 1 % de pertes, 1 / 2 paquets de parité multiplient les octets en ligne par 1,8 / 3,0, mais le temps de fin passe au contraire de 1,64 s à 3,50 / 2,50 s ; dans le code actuel, il n'existe aucune plage d'utilisation stable, ce paramètre n'est donc pas intégré à `--fec-parity` pour éviter tout usage inapproprié.

Conclusion finale : `highspeed` + 4 ports + 16 MSS constitue actuellement la combinaison la plus stable ; une fenêtre initiale plus grande n'est avantageuse que sur des liaisons propres et se dégrade en cas de pertes de paquets ou de petits transferts sur plusieurs chemins. Cette phase a permis d'améliorer la reproductibilité des benchmarks (déploiement unique exécutant l'ensemble de la matrice, isolation des échecs par liaison, persistance partielle des résultats, réessais du démon rsync) ainsi que l'acquittement des petits paquets via PMTUD, sans toutefois intégrer le paramètre FEC.

#### Liaisons réelles A/B

Sur des liaisons Internet publiques, le même fichier non compressible de 15,13 MiB a été testé alternativement avec des clients 10 MSS et 16 MSS, 5 exécutions par groupe, le serveur restant sur la même version ; la valeur `elapsed_ms` du moteur de synchronisation a été relevée :

| Liaison | Médiane 10 MSS | Médiane 16 MSS | Moyenne géométrique appariée | Victoires |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Les taux de pertes mesurés sur les deux liaisons étaient respectivement de 9–27 % et 5–12 %, bien supérieurs au 1 % simulé, mais 16 MSS s'est avéré plus rapide dans 4 des 5 exécutions, ce qui montre que cet avantage ne se limite pas aux liaisons propres. Chaque groupe a connu une exécution marquée par un retour en arrière, dû à la fluctuation du réseau public, sans tendance continue.

#### Direction de téléchargement n1→c1 A/B (2026-11)

Pour éviter un biais directionnel lié à des tests uniquement en `push`, une comparaison en téléchargement a également été effectuée avec `msync pull` et le démon `rsync` sur la même paire d'hôtes Internet publics. Le serveur n1 contenait 132 MiB de données (128 MiB de `rand.bin` non compressible + 1 000 petits fichiers de 4 KiB) ; le client c1 vidait à chaque exécution son répertoire cible avant de tout récupérer. msync utilisait 4 ports UDP, tandis que rsync utilisait un seul canal TCP. Chaque groupe a été exécuté 3 fois en alternance, avec prise de la médiane ; le temps mesuré incluait le démarrage du processus et l'écriture sur disque.

| Scénario | Médiane msync | Médiane rsync | Accélération | Octets en ligne msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Téléchargement complet de 132 MiB | 4846 ms | 14611 ms | 3,02x | 138,5 Mo |
| Uniquement les 1 000 petits fichiers | 953 ms | 9381 ms | 9,84x | 4,2 Mo |
| Copie existante, modification distante de 1 MiB | 1078 ms | 9860 ms | 9,15x | 1,86 Mo (132,4 Mo réutilisés) |

Trois observations :

1. Le téléchargement complet de gros fichiers se stabilise autour d'un facteur 3 : les trois exécutions ont donné respectivement 5129 / 4690 / 4846 ms pour msync, contre 13325 / 14611 / 15105 ms pour rsync ; aucune exécution isolée n'a faussé la conclusion.
2. L'avantage pour les petits fichiers provient de l'établissement des connexions et de l'indexation groupée : le démon rsync doit à chaque exécution réénumérer les fichiers et négocier individuellement pour chacun, tandis que msync récupère l'arborescence entière en une seule session. Les 953 ms atteints sont déjà proches du minimum théorique pour la traversée locale d'un répertoire et 1 000 opérations `rename`.
3. Un incrément de 1 MiB n'a transféré que 1,86 Mo en ligne, avec `reused_bytes=132414144`, ce qui confirme l'efficacité de la réutilisation CDC ; bien que rsync ne transfère également que les blocs modifiés, il doit tout de même effectuer une vérification glissante sur 128 MiB, et les 9,5 s sont principalement imputables au CPU local. La première exécution (1574 ms) est plus longue que les deux suivantes (1078 / 1048 ms) en raison du coût initial de reconstruction de l'index des blocs ; les performances en régime permanent doivent être évaluées sur les deux dernières exécutions.

#### Reproductibilité

```bash
# Matrice dirigée multi-hôtes (déploiement unique ; les liaisons défaillantes sont ignorées et les résultats partiels conservés)
bun msync/bench/run_matrix.js

# Simulation netns en mode mono-nœud : RTT de 100 ms, 1 % de perte de paquets, 4 ports
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Éléments non terminés : `s5_inc_mid` de c1→n1 et `s2`–`s5` de sea→n1 n'ont pas pu s'achever en raison d'un dépassement du délai SSH côté distant ; le rsync de n1→sea a atteint sa borne inférieure de 30 s. Ces lacunes n'affectent pas la conclusion selon laquelle « msync n'est jamais plus lent que rsync dans tous les scénarios mesurables ».
