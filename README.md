# Goulot

Montre en direct le débit de chaque programme sous Windows 11 et limite son **téléchargement** :
un programme précis (Steam, un navigateur, LM Studio…) ou le PC entier.

## Installation

1. Quitter l'ancienne version de Goulot si elle tourne (icône près de l'horloge, « Quitter Goulot »).
2. Dézipper `Goulot-x.y.z.zip` et déplacer le dossier `Goulot` dans `C:\Program Files\`
   (conseillé, voir « Sécurité »).
3. Lancer `goulot.exe` et accepter la demande de droits administrateur.

Les fichiers `goulot.exe`, `WinDivert.dll` et `WinDivert64.sys` doivent rester ensemble.
Goulot crée à côté d'eux `reglages.json` (vos limites) et un dossier `donnees` (fichiers de sa fenêtre).
Si Windows ou l'antivirus refuse ce dossier, les fichiers de la fenêtre vont dans votre profil
(`%LOCALAPPDATA%\be.albatapp.goulot`) ; Goulot le note alors dans `fenetre-dans-le-profil.txt`.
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
- Lancement avec Windows : une tâche planifiée « Goulot » est créée. Sur un portable, Windows ne la
  démarre que sur secteur.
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
  Windows. Elle ne charge rien d'internet, ne peut exécuter que ses propres scripts, et ne peut
  adresser au moteur que sept demandes, toutes vérifiées avant d'être appliquées.
- Goulot tourne avec les droits administrateur (le pilote l'impose), fenêtre comprise.
  Dans `C:\Program Files\`, seul un administrateur peut remplacer ses fichiers, ses réglages et les
  données de sa fenêtre : c'est pourquoi ce dossier est conseillé.
- Certains antivirus signalent WinDivert, parce que des outils douteux s'en servent aussi.
  L'option Windows « Intégrité de la mémoire » peut le bloquer ; Goulot l'indique alors.

## Désinstallation

Dans les réglages, désactiver « Lancer Goulot avec Windows », quitter Goulot, puis supprimer son
dossier. Le pilote se décharge à la fermeture (au plus tard au redémarrage de Windows).

## Fabrication

- `coeur/` : Rust sans dépendance à Windows (seau à jetons, lecture des paquets, réglages, calcul
  des débits). `cargo test -p goulot-coeur`.
- `appli/` : la partie Windows (pilote, moteur, fenêtre Tauri) et `appli/ui/`, la page de la fenêtre.
- `appli/essais/voir.py` : contrôle de la page dans Chrome avec un faux moteur
  (`python3 appli/essais/voir.py <dossier des captures>`).
- `pilote/` : les deux fichiers officiels de WinDivert 2.2.2, non modifiés, et leurs empreintes.
- GitHub fabrique `goulot.exe` à chaque envoi sur `main`, vérifie l'empreinte de WinDivert, bride pour
  de bon un téléchargement (un programme, puis le PC entier), essaie le lancement avec Windows,
  photographie la vraie fenêtre, puis publie le zip dans « Releases ».
