# Goulot

Montre en direct le débit de chaque programme sous Windows 11 et limite son **téléchargement** :
un programme précis (Steam, un navigateur, LM Studio…) ou le PC entier.

## Installation

1. Quitter l'ancienne version de Goulot si elle tourne (icône près de l'horloge, « Quitter Goulot »).
2. Dézipper `Goulot-x.y.z.zip` et déplacer le dossier `Goulot` dans `C:\Program Files\`
   (conseillé, voir « Sécurité »).
3. Lancer `goulot.exe` et accepter la demande de droits administrateur : elle concerne le seul
   moteur de Goulot, pas sa fenêtre (voir « Sécurité »).

Les fichiers `goulot.exe`, `WinDivert.dll` et `WinDivert64.sys` doivent rester ensemble.
Goulot crée à côté d'eux `reglages.json` (vos limites). Les fichiers de sa fenêtre vont dans votre
profil Windows (`%LOCALAPPDATA%\be.albatapp.goulot`).
Un ancien `reglages.json` (Goulot 0.x) est repris tel quel.

## Utilisation

- **La liste** montre chaque programme connecté au réseau, son téléchargement et son envoi,
  les plus gourmands en haut. Les cartes du dessus donnent les totaux et le nombre de limites en service.
- **Poser une limite** : double-clic sur la ligne, ou bouton « + ». Un curseur de 1 à 50 Mo/s s'ouvre ;
  flèches du clavier pour régler, Entrée pour appliquer, Échap pour annuler.
- **Changer ou retirer** : clic sur la pastille ou le crayon, puis « Sans limite » pour la retirer.
- **Limite en service** : l'interrupteur met la limite en pause sans la perdre (pastille grise).
- **Recherche et onglets** : Tous, Actifs (ceux qui échangent en ce moment), Limités.
- **Roue dentée** : limite « Tout le PC », lancement avec Windows, unité Mo/s ou Mbit/s.
- **Fermer la fenêtre** la range près de l'horloge : les limites continuent d'agir.
  Clic sur l'icône pour la rouvrir ; clic droit puis « Quitter Goulot » rend tout le débit.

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
  La fenêtre ne peut adresser au moteur que sept demandes, toutes vérifiées avant d'être appliquées :
  un défaut dans la fenêtre ne donne donc pas les droits administrateur.
- Limite à connaître : un programme malveillant déjà en route sous votre compte pourrait se faire
  passer pour la fenêtre. Il n'obtiendrait rien de plus que ces sept demandes (poser ou retirer des
  limites de débit, régler le lancement avec Windows).
- Dans `C:\Program Files\`, seul un administrateur peut remplacer les fichiers de Goulot et ses
  réglages : c'est pourquoi ce dossier est conseillé. Les données de la fenêtre, elles, sont dans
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
- `appli/essais/voir.py` : contrôle de la page dans Chrome avec un faux moteur
  (`python3 appli/essais/voir.py <dossier des captures>`).
- `pilote/` : les deux fichiers officiels de WinDivert 2.2.2, non modifiés, et leurs empreintes.
- GitHub fabrique `goulot.exe` à chaque envoi sur `main`, vérifie l'empreinte de WinDivert, bride pour
  de bon un téléchargement (un programme, puis le PC entier), essaie le lancement avec Windows,
  vérifie qu'un Goulot sans droits administrateur commande bien le moteur et qu'un autre programme
  est éconduit, photographie la vraie fenêtre, puis publie le zip dans « Releases ».
