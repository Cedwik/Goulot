# Goulot

Montre en direct le débit de chaque programme sous Windows 11 et limite son **téléchargement** :
un programme précis (Steam, un navigateur, LM Studio…) ou le PC entier. Depuis la version 1.2,
l'onglet **Mémoire** suit aussi la RAM et la mémoire de la carte graphique (VRAM) de chaque programme.
Depuis la version 1.3 : une épingle pour garder Goulot au premier plan, un **bandeau** toujours
visible avec les valeurs de votre choix, et une **fiche complète** par programme, watts compris.

## Installation

1. Quitter l'ancienne version de Goulot si elle tourne (icône près de l'horloge, « Quitter Goulot »).
2. Dézipper `Goulot-x.y.z.zip` et déplacer le dossier `Goulot` dans `C:\Program Files\`.
   Ailleurs (Bureau, Téléchargements…), Goulot fonctionne mais l'affiche en haut de sa fenêtre et
   refuse de se lancer avec Windows (voir « Sécurité »).
   Si vous déplacez le dossier plus tard, quittez Goulot d'abord ; au lancement suivant, Windows
   redemande les droits une fois, et « Lancer Goulot avec Windows », qui visait l'ancien dossier,
   est à réactiver dans les réglages (Goulot l'affiche).
3. Lancer `goulot.exe` et accepter la demande de droits administrateur : elle concerne le seul
   moteur de Goulot, pas sa fenêtre (voir « Sécurité »).

Les fichiers `goulot.exe`, `WinDivert.dll` et `WinDivert64.sys` doivent rester ensemble.
Goulot crée à côté d'eux `reglages.json` (vos limites). Les fichiers de sa fenêtre vont dans votre
profil Windows (`%LOCALAPPDATA%\be.albatapp.goulot`).
Un ancien `reglages.json` (Goulot 0.x) est repris tel quel.

## Utilisation

- **La liste** montre chaque programme connecté au réseau, son téléchargement et son envoi,
  les plus gourmands en haut. Les cartes du dessus donnent les totaux et le nombre de limites en service.
- **La fiche d'un programme** : clic sur son nom (voir « La fiche, l'épingle et le bandeau »).
- **Poser une limite** : double-clic sur la ligne, ou bouton « + ». Un curseur de 1 à 50 Mo/s s'ouvre ;
  flèches du clavier pour régler, Entrée pour appliquer, Échap pour annuler.
- **Changer ou retirer** : clic sur la pastille ou le crayon, puis « Sans limite » pour la retirer.
- **Limite en service** : l'interrupteur met la limite en pause sans la perdre (pastille grise).
- **Recherche et onglets** : Tous, Actifs (ceux qui échangent en ce moment), Limités.
- **Roue dentée** : limite « Tout le PC », lancement avec Windows, bandeau, puissance du processeur,
  unité Mo/s ou Mbit/s.
- **Fermer la fenêtre** la range près de l'horloge : les limites continuent d'agir.
  Clic sur l'icône pour la rouvrir ; clic droit puis « Quitter Goulot » rend tout le débit.

## L'onglet Mémoire

- **Les cartes** : RAM utilisée, VRAM utilisée, mémoire « sans propriétaire » (ce que Windows utilise
  et que la somme des programmes n'explique pas : Windows lui-même, les pilotes, la mémoire partagée),
  et ce qui est à surveiller. Un clic sur une carte filtre la liste ; un second clic la rend entière.
- **La liste** : RAM et VRAM de chaque programme, sa courbe sur une heure, son seuil d'alerte.
- **Seuil d'alerte** : bouton « + », puis un curseur de 0,5 à 32 Go. Quand le programme le dépasse,
  Windows affiche une notification, même fenêtre rangée. Une nouvelle alerte n'est donnée qu'une fois
  le programme nettement redescendu.
- **Détail** : un clic sur une ligne ouvre les courbes du programme sur 1 h, 24 h ou 7 jours,
  l'emplacement de son fichier, son heure de lancement et un repère sur sa plus forte hausse.
- **« Se cache ? »** : Goulot relève la mémoire en continu, même fenêtre rangée. Si l'activité d'un
  programme s'effondre (arrêt, processeur divisé par dix, VRAM divisée par deux) dans les secondes qui
  suivent l'ouverture d'un outil de contrôle (Gestionnaire des tâches, Process Explorer, Goulot
  lui-même…), c'est noté. À la deuxième fois, le programme est signalé. Ce n'est pas une preuve :
  un jeu ralentit aussi quand on le quitte des yeux. C'est une raison d'y regarder de plus près.
- L'historique est gardé tant que Goulot tourne ; il repart de zéro quand Goulot est quitté.
- `goulot.exe --memoire` ouvre directement cet onglet.
- En bas à gauche, ce que Goulot consomme lui-même, fenêtre comprise.

## La fiche, l'épingle et le bandeau

- **L'épingle**, en haut à droite à côté de « Réduire » : allumée, la fenêtre de Goulot reste devant
  les autres. Le choix est retenu.
- **La fiche d'un programme** (clic sur son nom, dans les deux onglets) réunit huit valeurs :
  téléchargement, envoi, RAM, VRAM, processeur, carte graphique, disque et consommation en watts.
  Dessous : la courbe de la mémoire, du débit, du processeur ou des watts sur 1 h, 24 h ou 7 jours,
  l'emplacement du programme, sa limite de débit, son seuil d'alerte et l'énergie estimée.
- **Les watts sont une estimation**, signalée par « ≈ ». La part de la carte graphique vient de la
  puissance que la carte mesure elle-même (cartes NVIDIA), répartie entre les programmes selon
  l'usage qu'ils en font. La part du processeur est calculée : sa puissance à pleine charge (65 W
  au départ, à régler dans la roue dentée) multipliée par la part du processeur que le programme
  utilise. L'écran, les disques et le reste du PC ne sont pas comptés. Si le capteur de la carte
  est illisible, la fiche le dit et ne compte que le processeur.
- **Le bandeau** : une petite barre toujours visible, au-dessus de la barre des tâches. Le petit
  bouton « + au-dessus d'une barre », qui apparaît au survol d'une ligne, d'une carte, ou dans la
  fiche, y envoie la valeur (il devient bleu) ; un second clic la retire. Douze valeurs au plus.
  Le bandeau se glisse où l'on veut et retient sa place ; double-clic ou clic droit ouvre Goulot ;
  sa croix le masque. Pour le réafficher : clic droit sur l'icône près de l'horloge, « Afficher le
  bandeau », ou la roue dentée (« Remettre à sa place » le ramène s'il est sorti de l'écran).
- Les débits ne sont comptés que lorsque quelqu'un les regarde : la fenêtre ouverte, ou un débit
  dans le bandeau affiché. La courbe « Débit » d'une fiche a donc des creux le reste du temps.

## L'onglet Disque : faire de la place

Depuis la 1.5, un troisième onglet réunit ce que font d'ordinaire trois logiciels.

- **Ce qui pèse.** « Analyser » parcourt un disque en arrière-plan, sans rien modifier (une à deux
  minutes pour un disque bien rempli). Les plus gros dossiers viennent d'abord ; un clic entre
  dedans. Goulot dit ce qu'il reconnaît : modèles d'IA, disque de WSL, jeux Steam, téléchargements,
  fichiers de Windows. « Ouvrir » montre l'élément dans l'Explorateur. La corbeille n'est proposée
  que pour ce qui vous appartient : votre dossier personnel (hors données des programmes) et les
  autres disques. Un second clic est demandé (« Jeter ? »), puis l'élément part à la Corbeille.
- **Programmes.** La liste des programmes installés, lue dans celle de Windows. « Désinstaller »
  (deux clics) lance le désinstallateur du programme lui-même, celui que Windows lancerait. Dessous,
  les dossiers de `Program Files` que plus aucun programme ne revendique : c'est une présomption,
  un programme sans installateur peut y figurer. Rien n'est coché d'avance ; « Voir » ouvre le
  dossier, « À la Corbeille » le jette, sur un second clic. Dans le doute, un dossier n'est pas
  proposé : un nom trop court, ou proche de celui d'un programme installé (même masqué), suffit à
  l'écarter.
- **Nettoyage.** Goulot vide lui-même, sur deux clics (le bouton annonce ce qui partira, et tout
  changement de case annule la confirmation) : les fichiers temporaires de votre compte
  vieux de plus d'un jour, les caches des navigateurs (Chrome, Edge, Brave, Vivaldi, Firefox), les
  rapports de plantage, et la Corbeille. « Liste » montre avant les plus gros fichiers concernés.
  Les restes de mises à jour, l'ancienne installation de Windows et ses fichiers temporaires sont
  mesurés, mais c'est Windows qui les vide : un bouton ouvre son nettoyage.

Les gestes qui effacent demandent toujours deux clics : le bouton change de couleur, et le second
clic ne compte qu'après un court instant, pour qu'un double clic ne confirme rien. Échap, ou un clic
ailleurs, annule. Un refus (de Windows ou du moteur) reste affiché jusqu'à ce qu'on le ferme.

Ce que Goulot ne fait jamais : toucher au registre de Windows, aux mots de passe, sessions et
historique des navigateurs, à vos documents, ni effacer quoi que ce soit avec les droits
administrateur. Le compactage du disque de WSL n'est pas automatisé (il arrête WSL et Docker).
L'analyse est oubliée quand la fenêtre est rangée, pour que Goulot reste léger. Les tailles sont
celles des fichiers : un dossier de Windows qui partage des fichiers peut paraître plus gros qu'il
ne l'est.

## Un programme léger

Depuis la 1.4, Goulot ne garde un navigateur intégré (WebView2, le composant qui affiche la fenêtre)
que lorsque la fenêtre est ouverte :

- **Fenêtre rangée** près de l'horloge : elle est fermée pour de bon. Il ne reste que le moteur,
  l'icône et le bandeau, quelques dizaines de Mo en tout. La mémoire, les alertes et les limites
  continuent d'être suivies.
- **Fenêtre ouverte** : le navigateur intégré est chargé à ce moment-là (une seconde environ), et
  la fenêtre reprend sa place et sa taille. Elle s'ouvre sur l'onglet Réseau.
- **Lancé avec Windows**, Goulot démarre rangé : aucun navigateur intégré n'est chargé tant que
  vous n'ouvrez pas la fenêtre.
- **Le bandeau** est dessiné par Windows lui-même, sans page web.
- Lancer `goulot.exe` alors que Goulot tourne déjà ouvre sa fenêtre.

## Si le moteur s'arrête

Le moteur peut s'arrêter sans que Goulot soit quitté : mise à jour du pilote de la carte graphique,
arrêt forcé, panne. Depuis la 1.3.1 :

- Avec « Lancer Goulot avec Windows » activé, le moteur est **relancé tout seul** en quelques
  secondes, sans demande de droits ; les limites et les réglages sont repris.
- Sinon, un message propose le bouton **« Relancer le moteur »** : Windows demande alors les droits
  administrateur, comme au lancement. Goulot ne fait jamais surgir cette demande de lui-même.
- Le capteur de la carte graphique est rebranché après une mise à jour du pilote (une à deux
  minutes). Goulot rend la bibliothèque du pilote dès qu'elle ne répond plus.

## Bon à savoir

- 1 Mo/s = 8 Mbit/s. Les fournisseurs d'accès parlent en Mbit/s, Steam et les navigateurs en Mo/s.
- La limite vaut pour tous les processus du même nom : `chrome.exe` désigne tout Chrome.
- Limiter `svchost.exe` limite d'un coup de nombreux services de Windows, dont Windows Update.
- « Tout le PC » s'ajoute aux limites par programme : un programme limité passe d'abord sous sa
  propre limite, puis sous celle du PC avec tous les autres.
- Un programme limité affiche le débit réellement laissé passer. Sous la seule limite du PC, les
  programmes affichent ce qui leur arrive, un peu au-dessus de ce qui passe.
- Tant qu'une limite est en service, tout le trafic entrant passe par Goulot : sur une fibre très
  rapide, le débit des programmes non limités peut baisser. Sans limite en service, il ne retient rien.
- Tant que la fenêtre est ouverte, Goulot reçoit une copie de chaque paquet pour compter les octets ;
  il n'en garde rien. Fenêtre rangée, le comptage s'arrête.
- Seul le téléchargement est limité, pas l'envoi. Les échanges internes au PC ne sont pas touchés.
- Lancement avec Windows : deux tâches planifiées sont créées, « Goulot » (la fenêtre, rangée près
  de l'horloge) et « Goulot moteur ». Tant qu'elles existent, Goulot se lance sans demande de droits.
  Sur un portable, Windows ne les démarre à l'ouverture de session que sur secteur.
- Une valeur hors du curseur peut être écrite à la main dans `reglages.json` (en Ko/s, de 10 à
  1 000 000), Goulot fermé.

## Sécurité

- Goulot n'ouvre aucun port, ne contacte aucun serveur et n'enregistre rien du trafic :
  il lit seulement le protocole, les ports et la taille de chaque paquet.
- Le bridage exige un pilote réseau. Goulot utilise
  [WinDivert 2.2.2](https://github.com/basil00/WinDivert), libre (LGPL) et signé.
  Avant de le charger, Goulot vérifie l'empreinte SHA-256 des deux fichiers ; s'ils ont été
  modifiés, il refuse de démarrer. Ils restent verrouillés tant que Goulot tourne.
- La fenêtre est une page embarquée dans `goulot.exe`, affichée par le composant WebView2 de
  Windows. Elle ne charge rien d'internet et ne peut exécuter que ses propres scripts.
- Depuis la version 1.1, `goulot.exe` tourne en deux exemplaires séparés :
  - **la fenêtre** (et l'icône près de l'horloge), sans aucun droit administrateur ;
  - **le moteur** (`goulot.exe --moteur`), seul à avoir les droits administrateur que le pilote
    impose. Il n'a pas de fenêtre et s'arrête dès que la fenêtre de Goulot est quittée.
- Ils se parlent par un canal interne au PC (un « tuyau nommé » de Windows), fermé aux autres
  ordinateurs et aux autres comptes du PC (administrateurs exceptés). Chacun vérifie que l'autre est bien le même `goulot.exe`.
  La fenêtre ne peut adresser au moteur que vingt demandes, toutes vérifiées avant d'être appliquées :
  un défaut dans la fenêtre ne donne donc pas les droits administrateur.
- Pour l'onglet Mémoire, le moteur lit la liste des processus, leurs compteurs de mémoire et de
  processeur, et le compteur de Windows pour la carte graphique. Il ne lit le contenu d'aucun
  programme et n'en modifie aucun. « Ouvrir le dossier » lance l'Explorateur depuis la fenêtre,
  donc sans droits administrateur, vers un emplacement donné par le moteur.
- Pour les watts de la carte graphique, le moteur charge `nvml.dll`, la bibliothèque du pilote
  NVIDIA, par son chemin complet dans le dossier système de Windows (`System32`), que seul un
  administrateur peut modifier. Aucun pilote supplémentaire n'est installé. Sans cette
  bibliothèque, Goulot s'en passe.
- Le bandeau est dessiné directement par Windows dans le `goulot.exe` sans droits administrateur :
  ni page web ni navigateur intégré pour lui. Il ne fait que lire ses valeurs auprès du moteur,
  se déplacer, se masquer et ouvrir Goulot. Relancer `goulot.exe` demande seulement au Goulot qui
  tourne d'ouvrir sa fenêtre.
- Onglet Disque : le moteur (administrateur) ne fait que lire et compter, il n'efface jamais rien.
  Toute suppression est faite par la fenêtre, sans droits : Goulot ne peut donc effacer que ce que
  vous pourriez effacer vous-même. Un dossier est désigné au moteur par des noms pris dans sa
  propre analyse, jamais par un chemin. Les dossiers à vider sont fixés dans le programme ; la page
  ne donne que le nom d'une famille. Avant d'envoyer un élément à la Corbeille, Goulot revérifie
  qu'il vous appartient ; pour un reste, qu'il figure toujours parmi les restes. Une commande de
  désinstallation est relue dans la liste de Windows et refusée si elle ne désigne pas un `.exe`
  par son chemin complet, ou si elle passe par un programme de Windows qui en lance d'autres. Un
  lien (jonction, lien symbolique) n'est jamais suivi ni effacé, y compris quand c'est le dossier à
  vider lui-même. Un chemin que Windows lirait autrement qu'il n'est écrit (point ou espace final,
  nom court `PROGRA~1`, flux `fichier:flux`, joker) est refusé, et le chemin réel, liens traversés,
  est revérifié avant tout envoi à la Corbeille. Un fichier temporaire n'est jugé vieux que si sa
  création aussi date de plus d'un jour : un fichier tout juste extrait reste.
- Limite à connaître : un programme malveillant déjà en route sous votre compte pourrait se faire
  passer pour la fenêtre. Il n'obtiendrait rien de plus que ces vingt demandes (poser ou retirer des
  limites de débit et des seuils d'alerte, régler le lancement avec Windows, le bandeau et
  l'épingle, lire les débits, la mémoire et l'activité des programmes, et, depuis la 1.5, lire le
  nom et la taille des dossiers des disques analysés).
- Dans `C:\Program Files\`, seul un administrateur peut remplacer les fichiers de Goulot et ses
  réglages. Ailleurs, n'importe quel programme pourrait remplacer `goulot.exe` ; or « Lancer Goulot
  avec Windows » crée une tâche qui démarre le moteur avec les droits administrateur sans rien
  demander. Depuis la 1.5.1, Goulot refuse donc cette option hors de `Program Files`, retire la
  tâche si elle existait, et l'affiche dans sa fenêtre. Le dossier « Program Files » est demandé à
  Windows lui-même, pas lu dans une variable qu'un autre programme pourrait changer. Les données de la fenêtre, elles, sont dans
  votre profil (le composant WebView2 refuse de travailler dans `Program Files`).
- Certains antivirus signalent WinDivert, parce que des outils douteux s'en servent aussi.
  L'option Windows « Intégrité de la mémoire » peut le bloquer ; Goulot l'indique alors.

## Désinstallation

Dans les réglages, désactiver « Lancer Goulot avec Windows », quitter Goulot, puis supprimer son
dossier et `%LOCALAPPDATA%\be.albatapp.goulot`. Le pilote se décharge à la fermeture (au plus tard au redémarrage de Windows).

## Fabrication

- `coeur/` : Rust sans dépendance à Windows (seau à jetons, lecture des paquets, réglages, calcul
  des débits). `cargo test -p goulot-coeur`.
- `appli/` : la partie Windows (pilote, moteur, canal entre le moteur et la fenêtre, fenêtre Tauri)
  et `appli/ui/`, la page de la fenêtre.
- `appli/ui/memoire.js` : l'onglet Mémoire ; `coeur/src/memoire.rs` : son suivi (historique, seuils,
  programmes qui se cachent), testé sans Windows ; `appli/src/win/sonde.rs` : les relevés de Windows.
- `appli/essais/voir.py` : contrôle de la page dans Chrome avec un faux moteur
  (`python3 appli/essais/voir.py <dossier des captures>`).
- `pilote/` : les deux fichiers officiels de WinDivert 2.2.2, non modifiés, et leurs empreintes.
- GitHub fabrique `goulot.exe` à chaque envoi sur `main`, vérifie l'empreinte de WinDivert, bride pour
  de bon un téléchargement (un programme, puis le PC entier), essaie le lancement avec Windows,
  vérifie qu'un Goulot sans droits administrateur commande bien le moteur et qu'un autre programme
  est éconduit, mesure la mémoire d'un programme qui en réserve 400 Mo, photographie la notification
  et la vraie fenêtre (onglets Réseau et Mémoire), puis publie le zip dans « Releases ».
