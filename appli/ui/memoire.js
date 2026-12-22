// Onglet « Mémoire » de Goulot : RAM et VRAM de chaque programme, seuils
// d'alerte, détail d'un programme. Comme le reste de la page, il ne fait
// qu'afficher : les mesures et les vérifications sont dans le moteur.
// Chargé après app.js, dont il reprend les outils (creer, element, invoquer…).
'use strict';

const GO = 2 ** 30;
const MO = 2 ** 20;
const POINTS_HEURE = 60;
/** Durées du détail : nombre de points, et minutes entre deux points. */
const DUREES = { heure: [60, 1], jour: [96, 15], semaine: [84, 120] };

let memoire = null;
let filtreMemoire = 'tous';
let rechercheMemoire = '';
let survolMemoire = false;
let courbesAttendues = 0; // moment à partir duquel redemander les courbes (elles changent une fois par minute)
const courbesMemoire = new Map(); // nom → Mo de RAM, minute par minute
let courbeGenerale = [];
const rangeesMemoire = new Map(); // nom → éléments de sa ligne
let detailNom = null; // programme dont le détail est ouvert
let detailDuree = 'heure';
let detail = null;

// ---------- textes ----------

/** Quantité de mémoire, donnée en octets. */
function taille(octets) {
  return octets >= GO ? nombre(octets / GO) + ' Go' : Math.round(octets / MO) + ' Mo';
}

const heure = (date) => String(date.getHours()).padStart(2, '0') + ':' + String(date.getMinutes()).padStart(2, '0');

/** Moment du lancement, donné en millisecondes depuis 1970. */
function lancement(ms) {
  if (!(ms > 0)) return '—';
  const date = new Date(ms);
  const jours = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(ms).setHours(0, 0, 0, 0)) / 864e5);
  if (jours === 0) return 'aujourd\'hui à ' + heure(date);
  if (jours === 1) return 'hier à ' + heure(date);
  return 'le ' + String(date.getDate()).padStart(2, '0') + '/' + String(date.getMonth() + 1).padStart(2, '0')
    + ' à ' + heure(date);
}

const suspect = (ligne) => ligne.coincidences >= 2;

// ---------- la liste ----------

function tracer(svg, ligne, valeurs) {
  // Les points les plus récents à droite ; un programme lancé depuis peu n'occupe que la fin.
  const maxi = Math.max(1, ...valeurs);
  const pas = 100 / (POINTS_HEURE - 1);
  const depart = POINTS_HEURE - valeurs.length;
  ligne.setAttribute('points', valeurs.length < 2 ? '' : valeurs.map((v, i) =>
    ((depart + i) * pas).toFixed(1) + ',' + (18 - (v / maxi) * 16).toFixed(1)).join(' '));
}

function creerRangeeMemoire(nom) {
  const rangee = creer('div', 'rangee');
  const caseNom = creer('div', 'nom');
  const vignette = creer('span', 'vignette', nom.charAt(0).toUpperCase());
  vignette.setAttribute('aria-hidden', 'true');
  const titre = creer('button', '', nom);
  titre.type = 'button';
  titre.title = nom;
  titre.dataset.detail = '';
  caseNom.append(vignette, titre);

  const colonne = (classe) => {
    const boite = creer('div', 'debit ' + classe);
    const chiffre = creer('span', 'chiffre');
    const barre = creer('span', 'barre');
    const plein = creer('i');
    barre.append(plein);
    boite.append(chiffre, barre, boutonBandeau(nom, classe));
    return { boite, chiffre, barre, plein };
  };
  const ram = colonne('ram');
  const vram = colonne('vram');

  const caseCourbe = creer('div');
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('class', 'trace');
  svg.setAttribute('viewBox', '0 0 100 20');
  svg.setAttribute('preserveAspectRatio', 'none');
  svg.setAttribute('aria-hidden', 'true');
  const trait = document.createElementNS('http://www.w3.org/2000/svg', 'polyline');
  svg.append(trait);
  caseCourbe.append(svg);

  const caseSeuil = creer('div', 'limite');
  const pastille = creer('button', 'pastille');
  pastille.type = 'button';
  const tiret = creer('span', 'tiret', '—');
  const plus = creer('button', 'petit plus', '+');
  plus.type = 'button';
  plus.setAttribute('aria-label', 'Poser un seuil d\'alerte sur ' + nom);
  caseSeuil.append(pastille, tiret, plus);

  rangee.append(caseNom, ram.boite, vram.boite, caseCourbe, caseSeuil);

  rangee.addEventListener('click', (e) => {
    if (!e.target.closest('button') || e.target.closest('[data-detail]')) ouvrirDetail(nom);
  });
  plus.addEventListener('click', () => ouvrirSeuil(nom));
  // La pastille d'un seuil mène à son réglage ; celle d'un programme à surveiller,
  // à son détail, comme le reste de la ligne.
  pastille.addEventListener('click', () => { if (pastille.dataset.detail === undefined) ouvrirSeuil(nom); });

  chargerIcone(nom, vignette);
  return { rangee, ram, vram, svg, trait, pastille, tiret, plus };
}

function majRangeeMemoire(r, ligne, maxRam, maxVram) {
  for (const [colonne, valeur, maxi] of [[r.ram, ligne.ram, maxRam], [r.vram, ligne.vram, maxVram]]) {
    colonne.chiffre.textContent = valeur > 0 ? taille(valeur) : '—';
    colonne.chiffre.classList.toggle('nul', !(valeur > 0));
    colonne.barre.hidden = !(valeur > 0);
    colonne.plein.style.width = Math.max(3, Math.min(100, (valeur / maxi) * 100)) + '%';
  }
  tracer(r.svg, r.trait, courbesMemoire.get(ligne.nom) || []);

  const cache = suspect(ligne);
  const pose = ligne.seuil !== null;
  r.pastille.hidden = !cache && !pose;
  r.tiret.hidden = cache || pose;
  r.plus.hidden = cache || pose;
  if (cache) {
    r.pastille.textContent = 'Se cache ? ' + ligne.coincidences + ' fois';
    r.pastille.title = 'Son activité s\'effondre quand un outil de contrôle s\'ouvre';
    r.pastille.dataset.detail = '';
  } else if (pose) {
    r.pastille.textContent = taille(ligne.seuil * MO) + (ligne.depasse ? ' dépassé' : '');
    r.pastille.title = 'Changer le seuil d\'alerte';
    delete r.pastille.dataset.detail;
  }
  r.pastille.className = 'pastille ' + (cache || ligne.depasse ? 'alerte' : 'seuil');
  r.rangee.classList.toggle('a-surveiller', cache || ligne.depasse);
}

function visibleMemoire(ligne) {
  if (rechercheMemoire && !ligne.nom.includes(rechercheMemoire)) return false;
  if (filtreMemoire === 'gourmands') return ligne.ram >= GO || ligne.vram >= GO;
  if (filtreMemoire === 'vram') return ligne.vram > 0;
  if (filtreMemoire === 'surveiller') return suspect(ligne) || ligne.depasse;
  return true;
}

function dessinerListeMemoire() {
  const conteneur = element('lignes-memoire');
  const lignes = memoire.lignes.filter(visibleMemoire);
  // Filtre « Carte graphique » : les plus gros occupants de la VRAM en haut.
  if (filtreMemoire === 'vram') lignes.sort((a, b) => b.vram - a.vram || a.nom.localeCompare(b.nom));
  const maxRam = Math.max(1, ...memoire.lignes.map((l) => l.ram));
  const maxVram = Math.max(1, ...memoire.lignes.map((l) => l.vram));
  const presents = new Set(lignes.map((l) => l.nom));
  for (const [nom, r] of rangeesMemoire) {
    if (!presents.has(nom)) {
      r.rangee.remove();
      rangeesMemoire.delete(nom);
    }
  }
  lignes.forEach((ligne, i) => {
    let r = rangeesMemoire.get(ligne.nom);
    if (!r) {
      r = creerRangeeMemoire(ligne.nom);
      rangeesMemoire.set(ligne.nom, r);
      conteneur.append(r.rangee);
    }
    majRangeeMemoire(r, ligne, maxRam, maxVram);
    if (!survolMemoire && conteneur.children[i] !== r.rangee) {
      conteneur.insertBefore(r.rangee, conteneur.children[i] || null);
    }
  });
  element('vide-memoire').hidden = lignes.length > 0;
}

// ---------- les cartes ----------

function dessinerCartesMemoire() {
  const m = memoire;
  element('mem-ram').textContent = taille(m.ram_utilisee);
  element('mem-ram-note').textContent = m.ram_totale > 0
    ? 'sur ' + taille(m.ram_totale) + ' · ' + Math.round((m.ram_utilisee / m.ram_totale) * 100) + ' %'
    : '';
  const mesuree = m.vram_utilisee > 0 || m.vram_totale !== null;
  element('mem-vram').textContent = mesuree ? taille(m.vram_utilisee) : '—';
  element('mem-vram-note').textContent = !mesuree
    ? 'Non mesurée sur ce PC'
    : m.vram_totale > 0
      ? 'sur ' + taille(m.vram_totale) + ' · ' + Math.round((m.vram_utilisee / m.vram_totale) * 100) + ' %'
      : 'Total de la carte inconnu';
  courbe(courbeGenerale.map((p) => p[0]), element('mem-trait-ram'), element('mem-aire-ram'), POINTS_HEURE);
  courbe(courbeGenerale.map((p) => p[1]), element('mem-trait-vram'), element('mem-aire-vram'), POINTS_HEURE);

  element('mem-ecart').textContent = taille(m.ecart);
  element('mem-ecart-note').textContent = m.ecart_hausse >= 1.5 * GO
    ? 'En hausse de ' + taille(m.ecart_hausse) + ' en 1 h'
    : 'Windows et pilotes · stable';

  const caches = m.lignes.filter(suspect);
  const depasses = m.lignes.filter((l) => l.depasse && !suspect(l));
  const seuils = m.lignes.filter((l) => l.seuil !== null).length;
  element('mem-surveiller').textContent = caches.length > 0
    ? pluriel(caches.length, 'programme se cache', 'programmes se cachent')
    : depasses.length > 0
      ? pluriel(depasses.length, 'seuil dépassé', 'seuils dépassés')
      : 'Rien à signaler';
  // Un seul nom, le plus important ; les autres sont comptés.
  const signales = [...caches, ...depasses];
  const etiquettes = signales.slice(0, 1).map((l) => creer('span', 'alerte programme', l.nom));
  if (signales.length > 1) etiquettes.push(creer('span', 'alerte', '+' + (signales.length - 1)));
  if (seuils > 0) etiquettes.push(creer('span', '', pluriel(seuils, 'seuil', 'seuils')));
  element('mem-etiquettes').replaceChildren(...etiquettes);
  element('mem-carte-surveiller').classList.toggle('alerte', caches.length + depasses.length > 0);

  element('astuce').textContent = 'Goulot lui-même : ' + taille(m.propre.ram) + ' de RAM · '
    + nombre(m.propre.processeur) + ' % du processeur';
}

function choisirFiltreMemoire(filtre) {
  filtreMemoire = filtre;
  for (const b of document.querySelectorAll('[data-filtre]')) {
    b.setAttribute('aria-pressed', String(b.dataset.filtre === filtre));
  }
  for (const c of document.querySelectorAll('[data-carte]')) {
    c.setAttribute('aria-pressed', String(filtre !== 'tous' && c.dataset.carte === filtre));
  }
  if (memoire) dessinerListeMemoire();
}

// ---------- mise à jour ----------

async function rafraichirMemoire(toutDeSuite) {
  const avecCourbes = toutDeSuite || Date.now() >= courbesAttendues;
  let recu;
  try {
    recu = await invoquer('memoire', { courbes: avecCourbes });
  } catch (e) {
    alerterMoteur('Goulot ne répond pas : ' + e);
    return;
  }
  if (avecCourbes) {
    courbesAttendues = Date.now() + 60000;
    courbesMemoire.clear();
    for (const ligne of recu.lignes) courbesMemoire.set(ligne.nom, ligne.courbe || []);
    courbeGenerale = recu.courbe || [];
  }
  memoire = recu;
  if (moduleActif !== 'memoire') return;
  dessinerCartesMemoire();
  dessinerListeMemoire();
}

// ---------- le seuil d'alerte (avec le curseur d'app.js) ----------

function seuilDe(nom) {
  const ligne = memoire && memoire.lignes.find((l) => l.nom === nom);
  if (ligne) return { seuil: ligne.seuil, ram: ligne.ram };
  return detail && detail.nom === nom ? { seuil: detail.seuil, ram: detail.ram } : { seuil: null, ram: 0 };
}

/** Le curseur compte en demi-gigaoctets : de 0,5 à 32 Go. */
function majCurseurSeuil() {
  const demis = Number(element('curseur-barre').value);
  element('curseur-valeur').textContent = nombre(demis / 2) + ' Go';
  element('curseur-detail').textContent = 'de mémoire (RAM) utilisée par le programme';
  element('curseur-mini').textContent = '0,5 Go';
  element('curseur-maxi').textContent = '32 Go';
}

function ouvrirSeuil(nom) {
  const dialogue = element('curseur');
  if (dialogue.open) return;
  cible = nom;
  reglage = 'seuil';
  const { seuil, ram } = seuilDe(nom);
  element('curseur-titre').textContent = nom;
  element('curseur-libelle').textContent = 'Alerte au-delà de';
  element('curseur-retirer').textContent = 'Sans alerte';
  element('curseur-retirer').hidden = seuil === null;
  bornerCurseur(1, 64, 1);
  // Sans seuil encore : la moitié en plus de ce que le programme utilise en ce moment.
  const depart = seuil !== null ? seuil / 512 : (ram * 1.5) / (GO / 2);
  element('curseur-barre').value = Math.min(64, Math.max(1, Math.ceil(depart)));
  majCurseurSeuil();
  dialogue.returnValue = '';
  dialogue.showModal();
  element('curseur-barre').focus();
}

async function fermerCurseurSeuil(nom, choix) {
  if (choix !== 'appliquer' && choix !== 'retirer') return;
  const mo = choix === 'appliquer' ? Number(element('curseur-barre').value) * 512 : null;
  try {
    await invoquer('seuil', { nom, mo });
  } catch (e) {
    alerter(String(e));
  }
  if (moduleActif === 'memoire') await rafraichirMemoire(false);
  if (detailNom !== null) rafraichirDetail();
}

// ---------- la fiche complète d'un programme ----------

/** Les courbes de la fiche : rangs des séries dans un point d'historique, et texte de l'échelle. */
const COURBES = {
  memoire: [[0, 1], (maxi) => taille(maxi * MO)],
  debit: [[4, 5], (maxi) => debit(maxi * 1000)],
  processeur: [[2], (maxi) => nombre(maxi / 10) + ' %'],
  watts: [[3], (maxi) => nombre(maxi / 10) + ' W'],
};
let detailCourbe = 'memoire';
const tuiles = new Map(); // valeur → éléments de sa tuile

/** Vitesse de lecture et d'écriture sur le disque, en octets par seconde. */
function vitesse(octets) {
  if (!(octets > 0)) return '—';
  if (octets < 1e6) return Math.max(1, Math.round(octets / 1000)) + ' Ko/s';
  return nombre(octets / 1e6) + ' Mo/s';
}

const watts = (w) => (w >= 10 ? Math.round(w) : nombre(w)) + ' W';

function creerTuiles(nom) {
  tuiles.clear();
  const boite = element('detail-tuiles');
  boite.replaceChildren();
  for (const [valeur, titre, couleur] of [
    ['recu', 'Téléchargement', 'vert'], ['envoye', 'Envoi', 'violet'], ['ram', 'RAM', 'vert'], ['vram', 'VRAM', 'violet'],
    ['processeur', 'Processeur', ''], ['gpu', 'Carte graphique', ''], ['disque', 'Disque', ''], ['watts', 'Consommation', 'orange'],
  ]) {
    const tuile = creer('div', 'tuile');
    const tete = creer('div', 'tuile-tete');
    tete.append(creer('span', '', titre), boutonBandeau(nom, valeur));
    const chiffre = creer('strong', couleur);
    const note = creer('span', 'carte-note');
    tuile.append(tete, chiffre, note);
    boite.append(tuile);
    tuiles.set(valeur, { chiffre, note });
    marquerEpingle(tete.lastChild);
  }
}

function dessinerDetail() {
  const d = detail;
  const ferme = d.processus === 0;
  element('detail-titre').textContent = d.nom;
  element('detail-sous-titre').textContent = ferme
    ? 'fermé'
    : pluriel(d.processus, 'processus', 'processus') + ' · lancé ' + lancement(d.debut);
  const poser = (valeur, chiffre, note) => {
    tuiles.get(valeur).chiffre.textContent = chiffre;
    tuiles.get(valeur).note.textContent = note;
  };
  const total = d.watts_gpu + d.watts_processeur;
  poser('recu', debit(d.recu), d.limite ? 'limité à ' + limite(d.limite.ko) + (d.limite.en_service ? '' : ' (pause)') : 'sans limite');
  poser('envoye', debit(d.envoye), '');
  poser('ram', ferme ? '—' : taille(d.ram), 'pic ' + taille(d.pic_ram));
  poser('vram', d.vram > 0 ? taille(d.vram) : '—', d.pic_vram > 0 ? 'pic ' + taille(d.pic_vram) : '');
  poser('processeur', nombre(d.processeur) + ' %', '');
  poser('gpu', d.capteur_gpu || d.gpu > 0 ? nombre(d.gpu) + ' %' : '—', '');
  poser('disque', vitesse(d.disque), 'lecture et écriture');
  poser('watts', '≈ ' + watts(total), 'estimation');
  element('detail-watts').textContent = d.capteur_gpu && d.watts_gpu < 0.05
    ? watts(d.watts_processeur) + ' estimés pour le processeur. Ce programme ne fait pas travailler la carte graphique.'
    : d.capteur_gpu
    ? 'dont ' + watts(d.watts_gpu) + ' pour la carte graphique (puissance mesurée, répartie selon l\'usage) et '
      + watts(d.watts_processeur) + ' estimés pour le processeur.'
    : watts(d.watts_processeur) + ' estimés pour le processeur. Le capteur de la carte graphique est illisible sur ce PC : sa part n\'est pas comptée.';

  element('detail-chemin').textContent = d.chemin || '—';
  element('detail-dossier').disabled = !d.chemin;
  element('detail-limite').textContent = d.limite
    ? limite(d.limite.ko) + (d.limite.en_service ? '' : ' (en pause)') : 'aucune';
  element('detail-alerte').textContent = d.seuil === null ? 'aucun seuil' : taille(d.seuil * MO) + ' de RAM';
  element('detail-seuil').textContent = d.seuil === null ? 'Poser un seuil' : 'Changer le seuil';
  element('detail-energie').textContent = (d.energie >= 1000 ? nombre(d.energie / 1000) + ' kWh' : Math.round(d.energie) + ' Wh')
    + ' depuis que Goulot le suit';
  element('detail-soupcon').textContent = d.coincidences > 0
    ? pluriel(d.coincidences, 'fois', 'fois') + ' : ' + (d.raison || '') + '. Une coïncidence peut être un hasard ; à partir de deux, le programme est signalé.'
    : 'rien à signaler';
  for (const b of document.querySelectorAll('[data-duree]')) {
    b.setAttribute('aria-pressed', String(b.dataset.duree === detailDuree));
  }
  for (const b of document.querySelectorAll('[data-courbe]')) {
    b.setAttribute('aria-pressed', String(b.dataset.courbe === detailCourbe));
  }

  const [capacite, minutes] = DUREES[detailDuree];
  const [rangs, echelle] = COURBES[detailCourbe];
  const points = d[detailDuree] || [];
  const lu = (p, rang) => Number(p[rang]) || 0;
  const maxi = Math.max(1, ...points.map((p) => Math.max(...rangs.map((rang) => lu(p, rang)))));
  const x = (i) => ((capacite - points.length + i) * 500) / (capacite - 1);
  const trace = (rang) => (rang === undefined || points.length < 2 ? '' : points.map((p, i) =>
    x(i).toFixed(1) + ',' + (146 - (lu(p, rang) / maxi) * 134).toFixed(1)).join(' '));
  element('detail-trait-ram').setAttribute('points', trace(rangs[0]));
  element('detail-trait-vram').setAttribute('points', trace(rangs[1]));
  element('detail-vide').hidden = points.length >= 2;

  // Le moment de chaque point : le dernier vient de se terminer.
  const moment = (i) => new Date(Date.now() - (points.length - i) * minutes * 60000);
  const libelle = (date) => (minutes >= 120
    ? String(date.getDate()).padStart(2, '0') + '/' + String(date.getMonth() + 1).padStart(2, '0') + ' ' : '') + heure(date);
  element('detail-debut').textContent = points.length >= 2 ? libelle(moment(0)) : '';
  element('detail-fin').textContent = points.length >= 2 ? 'maintenant · échelle de 0 à ' + echelle(maxi) : '';

  // Repère, sur la courbe de mémoire : la plus forte hausse d'un point au suivant, si elle atteint 1 Go.
  let hausse = 0;
  let rang = -1;
  for (let i = 1; detailCourbe === 'memoire' && i < points.length; i++) {
    const saut = Math.max(lu(points[i], 0) - lu(points[i - 1], 0), lu(points[i], 1) - lu(points[i - 1], 1));
    if (saut > hausse) { hausse = saut; rang = i; }
  }
  const repere = element('detail-repere');
  const marque = hausse >= 1024;
  if (marque) repere.setAttribute('d', 'M' + x(rang).toFixed(1) + ' 6v142');
  if (marque) repere.removeAttribute('hidden'); else repere.setAttribute('hidden', '');
  element('detail-milieu').textContent = marque ? libelle(moment(rang)) + ' · forte hausse'
    : detailCourbe === 'debit' && points.length >= 2 ? 'vert : reçu · violet : envoyé' : '';
}

async function rafraichirDetail() {
  const nom = detailNom;
  try {
    const recu = await invoquer('detail', { nom });
    if (detailNom !== nom) return;
    detail = recu;
    dessinerDetail();
  } catch (_) { /* programme oublié entre-temps : on garde le dernier détail affiché */ }
}

async function ouvrirDetail(nom) {
  const dialogue = element('detail');
  if (dialogue.open || detailNom !== null) return;
  detailNom = nom;
  try {
    detail = await invoquer('detail', { nom });
  } catch (e) {
    detailNom = null;
    alerter(String(e));
    return;
  }
  detailDuree = 'heure';
  detailCourbe = 'memoire';
  creerTuiles(nom);
  dessinerDetail();
  dialogue.showModal();
}

element('detail').addEventListener('close', () => { detailNom = null; });
for (const bouton of document.querySelectorAll('[data-duree]')) {
  bouton.addEventListener('click', () => {
    detailDuree = bouton.dataset.duree;
    if (detail) dessinerDetail();
  });
}
element('detail-dossier').addEventListener('click', async () => {
  try {
    await invoquer('ouvrir', { nom: detailNom });
  } catch (e) {
    alerter(String(e));
  }
});
element('detail-seuil').addEventListener('click', () => { if (detailNom !== null) ouvrirSeuil(detailNom); });
element('detail-debit').addEventListener('click', () => { if (detailNom !== null) ouvrirCurseur(detailNom); });
for (const bouton of document.querySelectorAll('[data-courbe]')) {
  bouton.addEventListener('click', () => {
    detailCourbe = bouton.dataset.courbe;
    if (detail) dessinerDetail();
  });
}
// La fiche ouverte se met à jour toutes les deux secondes, quel que soit l'onglet.
setInterval(() => { if (!document.hidden && detailNom !== null) rafraichirDetail(); }, 2000);

// ---------- recherche, filtres, cartes ----------

element('recherche-memoire').addEventListener('input', (e) => {
  rechercheMemoire = e.target.value.trim().toLowerCase();
  if (memoire) dessinerListeMemoire();
});
for (const bouton of document.querySelectorAll('[data-filtre]')) {
  bouton.addEventListener('click', () => choisirFiltreMemoire(bouton.dataset.filtre));
}
// Un clic sur une carte filtre la liste ; un second clic sur la même la rend entière.
for (const carte of document.querySelectorAll('[data-carte]')) {
  carte.addEventListener('click', () =>
    choisirFiltreMemoire(carte.dataset.carte === filtreMemoire ? 'tous' : carte.dataset.carte));
}
element('lignes-memoire').addEventListener('pointerenter', () => { survolMemoire = true; });
element('lignes-memoire').addEventListener('pointerleave', () => { survolMemoire = false; });

// ---------- mise à jour toutes les deux secondes, seulement onglet et fenêtre visibles ----------

setInterval(() => { if (!document.hidden && moduleActif === 'memoire') rafraichirMemoire(false); }, 2000);
if (location.hash === '#memoire') choisirModule('memoire');
