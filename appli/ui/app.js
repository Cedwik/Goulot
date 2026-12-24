// Interface de Goulot. Elle ne fait qu'afficher : toutes les décisions et
// toutes les vérifications sont dans le cœur Rust, appelé par `invoquer`.
'use strict';

const invoquer = (commande, parametres) => window.__TAURI__.core.invoke(commande, parametres);
const element = (id) => document.getElementById(id);
const PC = '*'; // nom réservé à la limite « Tout le PC »

let etat = null;
let onglet = 'tous';
let filtre = '';
let survol = false; // la souris est sur la liste : on ne change pas l'ordre des lignes
let cible = null; // programme dont on règle la limite, ou le seuil de mémoire
let reglage = 'limite'; // ce que règle le curseur : 'limite' (débit), 'seuil' (mémoire, voir memoire.js) ou 'puissance'
let epingles = new Set(); // valeurs envoyées au bandeau, sous la forme « valeur, saut de ligne, programme »
const rangees = new Map(); // nom → éléments de sa ligne
const historique = { recu: [], envoye: [] };
const POINTS = 40;

// ---------- textes ----------

function nombre(valeur) {
  const arrondi = Math.round(valeur * 10) / 10;
  return (Number.isInteger(arrondi) ? String(arrondi) : arrondi.toFixed(1)).replace('.', ',');
}

/** Débit constaté, donné en octets par seconde. */
function debit(octets) {
  if (!(octets > 0)) return '—';
  const [quantite, petit, grand] = etat && etat.en_mbit
    ? [octets * 8, 'kbit/s', 'Mbit/s']
    : [octets, 'Ko/s', 'Mo/s'];
  if (quantite < 1000) return '< 1 ' + petit;
  if (quantite < 1e6) return Math.floor(quantite / 1000) + ' ' + petit;
  return (Math.floor(quantite / 1e5) / 10).toFixed(1).replace('.', ',') + ' ' + grand;
}

/** Limite, donnée en Ko/s. */
function limite(ko) {
  const mo = ko / 1000;
  return etat && etat.en_mbit ? nombre(mo * 8) + ' Mbit/s' : nombre(mo) + ' Mo/s';
}

function pluriel(n, un, plusieurs) {
  return n + ' ' + (n > 1 ? plusieurs : un);
}

// ---------- petits outils d'affichage ----------

/**
 * Un nom venu du PC, rendu sûr à afficher : les caractères qui inversent le sens
 * de lecture (un « .exe » déguisé en « .pdf ») sont remplacés par un signe visible.
 */
function net(texte) {
  return String(texte).replace(/[\u202A-\u202E\u2066-\u2069\u200E\u200F\u061C]/g, '\uFFFD');
}

function creer(balise, classe, texte) {
  const e = document.createElement(balise);
  if (classe) e.className = classe;
  if (texte !== undefined) e.textContent = net(texte);
  return e;
}

function dessin(chemin) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('aria-hidden', 'true');
  const trace = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  trace.setAttribute('d', chemin);
  svg.append(trace);
  return svg;
}

function courbe(valeurs, trait, aire, capacite = POINTS) {
  const maxi = Math.max(1, ...valeurs);
  const pas = 104 / (capacite - 1);
  const depart = capacite - valeurs.length;
  const points = valeurs.map((v, i) =>
    ((depart + i) * pas).toFixed(1) + ',' + (50 - (v / maxi) * 46).toFixed(1));
  trait.setAttribute('points', points.join(' '));
  aire.setAttribute('points', points.length
    ? (depart * pas).toFixed(1) + ',52 ' + points.join(' ') + ' 104,52'
    : '');
}

// ---------- les valeurs envoyées au bandeau ----------

const DESSIN_BANDEAU = 'M8 2v6M5 5h6M2.5 11h11v3h-11z';
const NOMS_VALEURS = {
  recu: 'le téléchargement', envoye: 'l\'envoi', ram: 'la RAM', vram: 'la VRAM',
  processeur: 'le processeur', gpu: 'la carte graphique', disque: 'le disque', watts: 'la consommation',
};

/** Petit bouton qui met une valeur d'un programme dans le bandeau, ou l'en retire. */
function boutonBandeau(nom, valeur) {
  const bouton = creer('button', 'vers-bandeau');
  bouton.type = 'button';
  bouton.dataset.cible = nom;
  bouton.dataset.valeur = valeur;
  bouton.append(dessin(DESSIN_BANDEAU));
  marquerEpingle(bouton);
  return bouton;
}

function marquerEpingle(bouton) {
  const choisie = epingles.has(bouton.dataset.valeur + '\n' + bouton.dataset.cible);
  const qui = bouton.dataset.cible === PC ? 'du PC' : 'de ' + bouton.dataset.cible;
  bouton.setAttribute('aria-pressed', String(choisie));
  bouton.setAttribute('aria-label', (choisie ? 'Retirer du bandeau ' : 'Mettre dans le bandeau ')
    + NOMS_VALEURS[bouton.dataset.valeur] + ' ' + qui);
  bouton.title = choisie ? 'Retirer du bandeau' : 'Mettre dans le bandeau';
  const tuile = bouton.closest('.tuile');
  if (tuile) tuile.classList.toggle('choisie', choisie);
}

function majEpingles() {
  epingles = new Set((etat.bandeau || []).map(([nom, valeur]) => valeur + '\n' + nom));
  for (const bouton of document.querySelectorAll('.vers-bandeau')) marquerEpingle(bouton);
}

document.addEventListener('click', (e) => {
  const bouton = e.target.closest('.vers-bandeau');
  if (!bouton) return;
  e.stopPropagation();
  demander('epingler', {
    nom: bouton.dataset.cible, valeur: bouton.dataset.valeur, actif: bouton.getAttribute('aria-pressed') !== 'true',
  });
});

/** Icône du programme, lue par le cœur dans son .exe ; sinon la vignette à lettre reste. */
async function chargerIcone(nom, vignette) {
  try {
    const codee = await invoquer('icone', { nom });
    if (!codee) return;
    const brut = atob(codee);
    if (brut.length !== 32 * 32 * 4) return;
    const points = new Uint8ClampedArray(brut.length);
    for (let i = 0; i < brut.length; i++) points[i] = brut.charCodeAt(i);
    const toile = document.createElement('canvas');
    toile.width = 32;
    toile.height = 32;
    toile.getContext('2d').putImageData(new ImageData(points, 32, 32), 0, 0);
    vignette.replaceWith(toile);
  } catch (_) { /* pas d'icône : on garde la lettre */ }
}

// ---------- la liste ----------

function creerRangee(nom) {
  const rangee = creer('div', 'rangee');
  const caseNom = creer('div', 'nom');
  const vignette = creer('span', 'vignette', nom.charAt(0).toUpperCase());
  vignette.setAttribute('aria-hidden', 'true');
  const titre = creer('button', '', nom);
  titre.type = 'button';
  titre.title = nom + ' : voir sa fiche';
  caseNom.append(vignette, titre);
  titre.addEventListener('click', () => ouvrirDetail(nom));

  const colonneDebit = (classe) => {
    const boite = creer('div', 'debit ' + classe);
    const chiffre = creer('span', 'chiffre');
    const barre = creer('span', 'barre');
    const plein = creer('i');
    barre.append(plein);
    boite.append(chiffre, barre, boutonBandeau(nom, classe === 'recu' ? 'recu' : 'envoye'));
    return { boite, chiffre, barre, plein };
  };
  const recu = colonneDebit('recu');
  const envoi = colonneDebit('envoi');

  const caseLimite = creer('div', 'limite');
  const pastille = creer('button', 'pastille');
  pastille.type = 'button';
  const crayon = creer('button', 'petit');
  crayon.type = 'button';
  crayon.setAttribute('aria-label', 'Changer la limite de ' + nom);
  crayon.append(dessin('M2.5 13.5l.8-3.2 7.4-7.4 2.4 2.4-7.4 7.4z'));
  const tiret = creer('span', 'tiret', '—');
  const plus = creer('button', 'petit plus', '+');
  plus.type = 'button';
  plus.setAttribute('aria-label', 'Poser une limite sur ' + nom);
  caseLimite.append(pastille, crayon, tiret, plus);

  const caseService = creer('div', 'service');
  const bouton = creer('button', 'interrupteur');
  bouton.type = 'button';
  bouton.setAttribute('role', 'switch');
  bouton.setAttribute('aria-label', 'Limite de ' + nom + ' en service');
  bouton.append(creer('span'));
  caseService.append(bouton);

  rangee.append(caseNom, recu.boite, envoi.boite, caseLimite, caseService);

  const regler = () => ouvrirCurseur(nom);
  rangee.addEventListener('dblclick', (e) => { if (!e.target.closest('button')) regler(); });
  for (const b of [pastille, crayon, plus]) b.addEventListener('click', regler);
  bouton.addEventListener('click', () => basculer(nom, bouton.getAttribute('aria-checked') !== 'true'));

  chargerIcone(nom, vignette);
  return { rangee, recu, envoi, pastille, crayon, tiret, plus, bouton };
}

function majRangee(r, ligne, maxRecu, maxEnvoi) {
  for (const [colonne, valeur, maxi] of [[r.recu, ligne.recu, maxRecu], [r.envoi, ligne.envoye, maxEnvoi]]) {
    colonne.chiffre.textContent = debit(valeur);
    colonne.chiffre.classList.toggle('nul', !(valeur > 0));
    colonne.barre.hidden = !(valeur > 0);
    colonne.plein.style.width = Math.max(3, Math.min(100, (valeur / maxi) * 100)) + '%';
  }
  const posee = ligne.ko !== null;
  r.pastille.hidden = !posee;
  r.crayon.hidden = !posee;
  r.tiret.hidden = posee;
  r.plus.hidden = posee;
  if (posee) {
    r.pastille.textContent = limite(ligne.ko);
    r.pastille.classList.toggle('pause', !ligne.en_service);
    r.pastille.title = ligne.en_service ? 'Limite en service' : 'Limite en pause';
  }
  r.bouton.disabled = !posee;
  r.bouton.setAttribute('aria-checked', String(posee && ligne.en_service));
  r.rangee.classList.toggle('en-service', posee && ligne.en_service);
}

function visible(ligne) {
  if (filtre && !ligne.nom.includes(filtre)) return false;
  if (onglet === 'actifs') return ligne.recu + ligne.envoye > 0;
  if (onglet === 'limites') return ligne.ko !== null;
  return true;
}

function dessinerListe() {
  const conteneur = element('lignes');
  const lignes = etat.lignes.filter(visible);
  const maxRecu = Math.max(1, ...etat.lignes.map((l) => l.recu));
  const maxEnvoi = Math.max(1, ...etat.lignes.map((l) => l.envoye));
  const presents = new Set(lignes.map((l) => l.nom));
  for (const [nom, r] of rangees) {
    if (!presents.has(nom)) {
      r.rangee.remove();
      rangees.delete(nom);
    }
  }
  lignes.forEach((ligne, i) => {
    let r = rangees.get(ligne.nom);
    if (!r) {
      r = creerRangee(ligne.nom);
      rangees.set(ligne.nom, r);
      conteneur.append(r.rangee);
    }
    majRangee(r, ligne, maxRecu, maxEnvoi);
    // Souris sur la liste : l'ordre ne bouge pas, pour ne pas faire fuir la ligne visée.
    if (!survol && conteneur.children[i] !== r.rangee) {
      conteneur.insertBefore(r.rangee, conteneur.children[i] || null);
    }
  });
  element('vide').hidden = lignes.length > 0;
}

// ---------- le reste de la fenêtre ----------

function dessinerResume() {
  const recu = etat.lignes.reduce((s, l) => s + l.recu, 0);
  const envoye = etat.lignes.reduce((s, l) => s + l.envoye, 0);
  element('total-recu').textContent = recu > 0 ? debit(recu) : debit(1).replace('< 1', '0');
  element('total-envoye').textContent = envoye > 0 ? debit(envoye) : debit(1).replace('< 1', '0');
  courbe(historique.recu, element('trait-recu'), element('aire-recu'));
  courbe(historique.envoye, element('trait-envoye'), element('aire-envoye'));

  const actives = etat.lignes.filter((l) => l.recu + l.envoye > 0).length;
  element('detectees').textContent = pluriel(etat.lignes.length, 'détectée', 'détectées');
  element('actives').textContent = pluriel(actives, 'active', 'actives');

  const regles = etat.lignes.filter((l) => l.ko !== null && l.en_service);
  const pcActif = etat.pc !== null && etat.pc.en_service;
  const total = regles.length + (pcActif ? 1 : 0);
  element('regles').textContent = total === 0 ? 'Aucune règle active' : pluriel(total, 'règle active', 'règles actives');
  const etiquettes = [];
  if (pcActif) etiquettes.push(limite(etat.pc.ko) + ' (tout le PC)');
  for (const l of regles) etiquettes.push(limite(l.ko) + ' (' + l.nom + ')');
  const boite = element('etiquettes');
  boite.replaceChildren(...etiquettes.slice(0, 2).map((t) => creer('span', '', t)));
  if (etiquettes.length > 2) boite.append(creer('span', '', '+' + (etiquettes.length - 2)));
}

function dessinerReglages() {
  const pc = etat.pc;
  const pastille = element('pc-limite');
  pastille.textContent = pc ? limite(pc.ko) : 'Poser une limite';
  pastille.className = 'pastille' + (pc ? (pc.en_service ? '' : ' pause') : ' vide');
  const service = element('pc-service');
  service.disabled = !pc;
  service.setAttribute('aria-checked', String(!!pc && pc.en_service));
  element('demarrage').setAttribute('aria-checked', String(etat.demarrage));
  // Hors de « Program Files », le lancement avec Windows est refusé : la page dit pourquoi.
  const ailleurs = etat.emplacement_sur === false;
  element('demarrage').disabled = ailleurs && !etat.demarrage;
  element('demarrage-note').textContent = ailleurs
    ? 'Indisponible : installez le dossier de Goulot dans « C:\\Program Files ». Ailleurs, un autre programme pourrait prendre sa place.'
    : 'Démarre réduit près de l\'horloge';
  // Goulot a changé de dossier : ses tâches de lancement visaient l'ancien, le moteur les a retirées.
  const deplace = !ailleurs && etat.lancement_retire === true && !etat.demarrage;
  element('emplacement').hidden = !ailleurs && !deplace;
  element('emplacement').textContent = deplace
    ? 'Goulot a changé de dossier : « Lancer Goulot avec Windows » visait l\'ancien et a été désactivé. Réactivez-le dans les réglages (roue dentée).'
    : 'Goulot n\'est pas installé dans « C:\\Program Files ». Il fonctionne, mais un autre programme pourrait remplacer ses fichiers : déplacez son dossier dans « C:\\Program Files » dès que possible.';
  for (const b of document.querySelectorAll('[data-unite]')) {
    b.setAttribute('aria-pressed', String((b.dataset.unite === 'mbit') === etat.en_mbit));
  }
  element('bandeau-visible').setAttribute('aria-checked', String(!!etat.bandeau_visible));
  element('puissance').textContent = etat.processeur_watts + ' W';
  element('puissance').className = 'pastille vide';
  element('premier-plan').setAttribute('aria-pressed', String(!!etat.premier_plan));
  element('premier-plan').title = etat.premier_plan ? 'Goulot reste au premier plan' : 'Garder Goulot au premier plan';
}

function dessinerPied() {
  // « 1.3 » pour 1.3.0, « 1.3.1 » pour une version de correction.
  const version = etat.version.replace(/\.0$/, '');
  const date = new Date(etat.date);
  const deux = (n) => String(n).padStart(2, '0');
  element('version').textContent = Number.isNaN(date.getTime())
    ? 'Goulot ' + version + ' · version de développement'
    : 'Goulot ' + version + ' · mis à jour le ' + deux(date.getDate()) + '/' + deux(date.getMonth() + 1)
      + '/' + date.getFullYear() + ' à ' + deux(date.getHours()) + ':' + deux(date.getMinutes());
}

// Deux sortes de messages : l'état du moteur, redit à chaque rafraîchissement, et le
// refus d'une action, qui reste affiché jusqu'à ce qu'on le ferme ou qu'un autre le remplace.
let erreurMoteur = '';
let erreurAction = '';
const MOTEUR_ARRETE = 'Le moteur de Goulot s\'est arrêté.';

function montrerAlerte() {
  const texte = erreurAction || erreurMoteur;
  element('alerte').hidden = !texte;
  element('alerte-texte').textContent = net(texte);
  // Moteur arrêté et relance automatique impossible : un bouton la propose.
  element('relancer').hidden = !texte.includes(MOTEUR_ARRETE);
  element('alerte-fermer').hidden = !erreurAction;
}

/** Le refus d'une action : affiché jusqu'à sa fermeture. Un message vide l'efface. */
function alerter(message) {
  erreurAction = String(message || '');
  montrerAlerte();
}

/** L'état du moteur : remplacé à chaque rafraîchissement. */
function alerterMoteur(message) {
  erreurMoteur = String(message || '');
  // Le moteur répond de nouveau : un message qui disait le contraire n'a plus lieu d'être.
  if (!erreurMoteur && erreurAction.includes(MOTEUR_ARRETE)) erreurAction = '';
  montrerAlerte();
}

element('alerte-fermer').addEventListener('click', () => alerter(''));

element('relancer').addEventListener('click', async () => {
  element('relancer').disabled = true;
  element('alerte-texte').textContent = 'Relance du moteur…';
  try {
    await invoquer('relancer');
    alerter('');
    await rafraichir(false);
    // Ce que l'onglet Disque affichait venait de l'ancien moteur.
    if (moduleActif === 'disque') ouvrirDisque();
  } catch (e) {
    alerter(e);
  }
  element('relancer').disabled = false;
});

function dessiner() {
  alerterMoteur(etat.erreur);
  dessinerResume();
  dessinerListe();
  dessinerReglages();
  majEpingles();
  dessinerPied();
  if (cible !== null) majCurseur();
}

async function rafraichir(mesure) {
  try {
    etat = await invoquer('etat');
  } catch (e) {
    alerterMoteur('Goulot ne répond pas : ' + e);
    return;
  }
  if (mesure) {
    for (const [cle, champ] of [['recu', 'recu'], ['envoye', 'envoye']]) {
      historique[cle].push(etat.lignes.reduce((s, l) => s + l[champ], 0));
      if (historique[cle].length > POINTS) historique[cle].shift();
    }
  }
  dessiner();
}

/** Envoie une demande au cœur puis réaffiche ; un refus s'affiche en clair. */
async function demander(commande, parametres) {
  try {
    await invoquer(commande, parametres);
    alerter('');
  } catch (e) {
    alerter(String(e));
  }
  await rafraichir(false);
}

const basculer = (nom, actif) => demander('activer', { nom, actif });

// ---------- le curseur ----------

function limiteDe(nom) {
  if (!etat) return null;
  if (nom === PC) return etat.pc;
  const ligne = etat.lignes.find((l) => l.nom === nom);
  return ligne && ligne.ko !== null ? { ko: ligne.ko, en_service: ligne.en_service } : null;
}

function majCurseur() {
  if (reglage === 'seuil') { majCurseurSeuil(); return; }
  if (reglage === 'puissance') {
    element('curseur-valeur').textContent = element('curseur-barre').value + ' W';
    element('curseur-detail').textContent = 'PC de bureau : 65 à 125 W en général · portable : 15 à 45 W';
    element('curseur-mini').textContent = '10 W';
    element('curseur-maxi').textContent = '300 W';
    return;
  }
  const mo = Number(element('curseur-barre').value);
  const [gros, detail] = etat && etat.en_mbit
    ? [nombre(mo * 8) + ' Mbit/s', 'soit ' + nombre(mo) + ' Mo/s']
    : [nombre(mo) + ' Mo/s', 'soit ' + nombre(mo * 8) + ' Mbit/s'];
  element('curseur-valeur').textContent = gros;
  element('curseur-detail').textContent = detail;
  element('curseur-mini').textContent = limite(1000);
  element('curseur-maxi').textContent = limite(50000);
}

function ouvrirCurseur(nom) {
  const dialogue = element('curseur');
  if (dialogue.open) return;
  cible = nom;
  reglage = 'limite';
  const actuelle = limiteDe(nom);
  element('curseur-titre').textContent = nom === PC ? 'Tout le PC' : nom;
  element('curseur-libelle').textContent = 'Débit maximal de téléchargement';
  element('curseur-retirer').textContent = 'Sans limite';
  bornerCurseur(1, 50, 1);
  element('curseur-barre').value = actuelle ? Math.min(50, Math.max(1, Math.round(actuelle.ko / 1000))) : 10;
  element('curseur-retirer').hidden = !actuelle;
  majCurseur();
  dialogue.returnValue = '';
  dialogue.showModal();
  element('curseur-barre').focus();
}

/** Le même curseur sert à trois réglages : chacun pose ses bornes avant sa valeur. */
function bornerCurseur(mini, maxi, pas) {
  const barre = element('curseur-barre');
  barre.min = mini;
  barre.max = maxi;
  barre.step = pas;
}

function ouvrirPuissance() {
  const dialogue = element('curseur');
  if (dialogue.open || !etat) return;
  cible = PC;
  reglage = 'puissance';
  element('curseur-titre').textContent = 'Puissance du processeur';
  element('curseur-libelle').textContent = 'À pleine charge';
  element('curseur-retirer').hidden = true;
  bornerCurseur(10, 300, 5);
  element('curseur-barre').value = Math.min(300, etat.processeur_watts);
  majCurseur();
  dialogue.returnValue = '';
  dialogue.showModal();
  element('curseur-barre').focus();
}

element('curseur-barre').addEventListener('input', majCurseur);
element('curseur').addEventListener('close', () => {
  const nom = cible;
  const choix = element('curseur').returnValue;
  cible = null;
  if (nom === null) return;
  if (reglage === 'seuil') { fermerCurseurSeuil(nom, choix); return; }
  if (reglage === 'puissance') {
    if (choix === 'appliquer') demander('puissance', { watts: Number(element('curseur-barre').value) });
    return;
  }
  if (choix === 'appliquer') demander('limiter', { nom, ko: Number(element('curseur-barre').value) * 1000 });
  if (choix === 'retirer') demander('limiter', { nom, ko: null });
});
for (const bouton of document.querySelectorAll('[data-fermer]')) {
  bouton.addEventListener('click', () => bouton.closest('dialog').close(bouton.dataset.fermer));
}

// ---------- réglages ----------

for (const bouton of document.querySelectorAll('.ouvrir-reglages')) {
  bouton.addEventListener('click', () => {
    if (etat) dessinerReglages();
    element('reglages').showModal();
  });
}
element('pc-limite').addEventListener('click', () => ouvrirCurseur(PC));
element('pc-service').addEventListener('click', () =>
  basculer(PC, element('pc-service').getAttribute('aria-checked') !== 'true'));
element('demarrage').addEventListener('click', () =>
  demander('demarrage', { actif: element('demarrage').getAttribute('aria-checked') !== 'true' }));
for (const bouton of document.querySelectorAll('[data-unite]')) {
  bouton.addEventListener('click', () => demander('unite', { mbit: bouton.dataset.unite === 'mbit' }));
}
element('bandeau-visible').addEventListener('click', () =>
  demander('bandeau_visible', { actif: element('bandeau-visible').getAttribute('aria-checked') !== 'true' }));
element('bandeau-replacer').addEventListener('click', () => demander('bandeau_replacer'));
element('puissance').addEventListener('click', ouvrirPuissance);
// L'épingle de la barre de titre : Goulot reste devant les autres fenêtres.
element('premier-plan').addEventListener('click', () =>
  demander('premier_plan', { actif: element('premier-plan').getAttribute('aria-pressed') !== 'true' }));

// ---------- les modules : Réseau, Mémoire ----------

let moduleActif = 'reseau';
const MODULES = {
  reseau: ['Débits en direct · Gestionnaire de vitesse', 'Clic sur un nom : sa fiche · double-clic sur une ligne : sa limite.'],
  memoire: ['Mémoire en direct · RAM et VRAM', ''],
  disque: ['Disque · faire de la place', ''],
};

function choisirModule(nom) {
  // Changer d'onglet annule une confirmation en attente et referme un refus déjà lu.
  if (typeof desarmer === 'function') desarmer();
  alerter('');
  moduleActif = nom;
  for (const bouton of document.querySelectorAll('[data-module]')) {
    bouton.setAttribute('aria-current', bouton.dataset.module === nom ? 'page' : 'false');
  }
  element('vue-reseau').hidden = nom !== 'reseau';
  element('vue-memoire').hidden = nom !== 'memoire';
  element('vue-disque').hidden = nom !== 'disque';
  element('sous-titre').textContent = MODULES[nom][0];
  element('astuce').textContent = MODULES[nom][1];
  if (nom === 'memoire') rafraichirMemoire(true);
  if (nom === 'disque') ouvrirDisque();
}
for (const bouton of document.querySelectorAll('[data-module]')) {
  bouton.addEventListener('click', () => choisirModule(bouton.dataset.module));
}

// ---------- recherche, onglets, fenêtre ----------

element('recherche').addEventListener('input', (e) => {
  filtre = e.target.value.trim().toLowerCase();
  if (etat) dessinerListe();
});
for (const bouton of document.querySelectorAll('[data-onglet]')) {
  bouton.addEventListener('click', () => {
    onglet = bouton.dataset.onglet;
    for (const b of document.querySelectorAll('[data-onglet]')) {
      b.setAttribute('aria-pressed', String(b === bouton));
    }
    if (etat) dessinerListe();
  });
}
element('lignes').addEventListener('pointerenter', () => { survol = true; });
element('lignes').addEventListener('pointerleave', () => { survol = false; });

for (const bouton of document.querySelectorAll('[data-fenetre]')) {
  bouton.addEventListener('click', () => invoquer('fenetre', { action: bouton.dataset.fenetre }));
}
// L'en-tête remplace la barre de titre : on y attrape la fenêtre pour la déplacer.
element('entete').addEventListener('mousedown', (e) => {
  if (e.button !== 0 || e.target.closest('button')) return;
  invoquer('fenetre', { action: e.detail === 2 ? 'agrandir' : 'deplacer' });
});
// Le menu du navigateur (recharger, etc.) n'a rien à faire ici.
window.addEventListener('contextmenu', (e) => e.preventDefault());

// ---------- mise à jour chaque seconde, seulement quand la fenêtre est visible ----------

setInterval(() => { if (!document.hidden) rafraichir(true); }, 1000);
document.addEventListener('visibilitychange', () => { if (!document.hidden) rafraichir(false); });
rafraichir(false);
