# Goulot

Limite le débit de **téléchargement** d'un programme précis sous Windows 11
(Steam, un navigateur, un lanceur de jeu…), depuis une icône près de l'horloge.

## Installation

1. Dézipper `Goulot-x.y.z.zip`.
2. Déplacer le dossier `Goulot` dans `C:\Program Files\` (conseillé, voir « Sécurité »).
3. Lancer `goulot.exe` et accepter la demande de droits administrateur.

Les trois fichiers `goulot.exe`, `WinDivert.dll` et `WinDivert64.sys` doivent rester ensemble.

## Utilisation

Cliquer sur l'icône (carré avec une flèche vers le bas) :

- **Limiter une application** : la liste des programmes connectés au réseau en ce moment.
  Choisir un programme : une petite fenêtre s'ouvre au-dessus de l'horloge, avec un curseur
  de 1 à 50 Mo/s. Régler à la souris ou aux flèches du clavier, puis **Appliquer**.
- Les programmes limités apparaissent en haut du menu, avec leur limite et leur débit du moment.
  **Changer la limite…** rouvre le curseur, **Sans limite** retire la limite.
- **Débits en direct…** : une fenêtre qui montre, seconde par seconde, le téléchargement et
  l'envoi de chaque programme, les plus gourmands en haut. Un double-clic sur une ligne ouvre
  le curseur pour ce programme.
- **Quitter Goulot** rend tout le débit à tout le monde.

L'icône est orange quand au moins une limite agit, grise sinon.
Les limites sont gardées dans `reglages.json`, à côté de `goulot.exe`, et reprises au prochain lancement.
Une valeur hors du curseur peut y être écrite à la main (en Ko/s, de 10 à 1 000 000), Goulot fermé.

## Bon à savoir

- Les débits sont en Ko/s et Mo/s (1 Mo/s = 8 Mbit/s), comme les affichent Steam ou les navigateurs.
- La limite vaut pour tous les processus du même nom : `chrome.exe` désigne tout Chrome.
- Limiter `svchost.exe` limite d'un coup de nombreux services de Windows, dont Windows Update.
- Une connexion ouverte à l'instant peut échapper à la limite pendant une fraction de seconde.
- Tant qu'une limite existe, tout le trafic entrant passe par Goulot : sur une fibre très rapide,
  le débit des programmes non limités peut baisser. Sans aucune limite, Goulot ne touche à rien.
- Tant que « Débits en direct » est ouverte, Goulot reçoit une copie de chaque paquet pour compter
  les octets ; il n'en retient aucun et n'en garde rien. Fenêtre fermée, le comptage s'arrête.
- Dans cette fenêtre, un programme limité affiche le débit réellement laissé passer.
- Seul le téléchargement est limité, pas l'envoi. Les échanges internes au PC ne sont pas touchés.
- Goulot ne se lance pas tout seul au démarrage de Windows.

## Sécurité

- Goulot n'ouvre aucun port, ne contacte aucun serveur et n'enregistre rien du trafic :
  il lit seulement le protocole, les ports et la taille de chaque paquet, pour savoir à quel
  programme il appartient et combien il pèse.
- Le bridage du téléchargement exige un pilote réseau. Goulot utilise
  [WinDivert 2.2.2](https://github.com/basil00/WinDivert), libre (LGPL) et signé.
  Avant de le charger, Goulot vérifie l'empreinte SHA-256 des deux fichiers ; s'ils ont été
  modifiés, il refuse de démarrer. Ils restent verrouillés tant que Goulot tourne.
- Goulot tourne avec les droits administrateur (le pilote l'impose). Dans `C:\Program Files\`,
  seul un administrateur peut remplacer ses fichiers : c'est pourquoi ce dossier est conseillé.
- Certains antivirus signalent WinDivert, parce que des outils douteux s'en servent aussi.
  L'option Windows « Intégrité de la mémoire » peut le bloquer ; Goulot l'indique alors.

## Désinstallation

Quitter Goulot, puis supprimer son dossier. Le pilote se décharge à la fermeture
(au plus tard au redémarrage de Windows).

## Fabrication

Le cœur (seau à jetons, lecture des paquets, réglages) est en Rust et testé sans Windows :
`cargo test`. GitHub fabrique `goulot.exe` à chaque envoi sur `main`, vérifie l'empreinte de
WinDivert, bride pour de bon un téléchargement à 200 Ko/s pour contrôler le résultat,
puis publie le zip dans « Releases ».
