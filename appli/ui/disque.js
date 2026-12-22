// Onglet Disque : ce qui pèse, les programmes installés et leurs restes, le nettoyage.
// La page ne fait qu'afficher : les tailles viennent du moteur, et toute suppression
// est revérifiée par Goulot avant d'être faite.
'use strict';

const ASTUCES_DISQUE = {
  poids: 'Supprimer envoie à la Corbeille, après confirmation de Windows. Ce qui appartient à Windows est protégé.',
  programmes: 'Chaque programme est retiré par son propre désinstallateur. Goulot ne touche pas au registre de Windows.',
  nettoyage: 'Ici, les fichiers sont effacés pour de bon : regardez la liste avant. Rien n\'est vidé sans votre clic.',
};
const DESSIN_DOSSIER = 'M1.5 4h4.5l1.5 1.5h7v7.5h-13z';
const DESSIN_FICHIER = 'M3 1.5h7l3 3v10H3z';
const DESSIN_CORBEILLE = 'M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 8.5h6l.5-8.5';
const DESSIN_COCHE = 'M2 6.5l2.5 2.5L10 3.5';

// Ce que Goulot sait vider lui-même, puis ce que seul Windows peut vider.
const FAMILLES = {
  temporaires: ['Fichiers temporaires', 'Brouillons laissés par les programmes, vieux de plus d\'un jour. Rien à perdre.'],
  navigateurs: ['Caches des navigateurs', 'Pages et images gardées en mémoire. Mots de passe, sessions et historique conservés.'],
  plantages: ['Rapports de plantage', 'Traces d\'anciennes pannes de programmes. Utiles seulement pour un diagnostic.'],
  corbeille: ['Corbeille', 'Ce que vous avez déjà jeté. Windows demandera confirmation ; plus de récupération ensuite.'],
  telechargements: ['Téléchargements de plus d\'un an', 'Vos propres fichiers : Goulot ne les vide pas, à vous de trier.'],
  mises_a_jour: ['Restes des mises à jour de Windows', 'Fichiers d\'installation déjà appliqués.'],
  windows_temp: ['Fichiers temporaires de Windows', 'Brouillons laissés par Windows et les installateurs.'],
  ancien_windows: ['Ancienne installation de Windows', 'Permet de revenir à la version précédente. Une fois vidée, plus de retour possible.'],
  rapports: ['Rapports d\'erreurs de Windows', 'Traces d\'anciennes pannes, gardées par Windows.'],
  pilotes: ['Anciens installateurs des pilotes NVIDIA', 'Copies des pilotes précédents. Windows ne les vide pas : à supprimer à la main.'],
};

let disqueVue = 'poids';
let disqueNoms = []; // dossier affiché, par ses noms depuis la racine du lecteur
let disqueLecteur = null; // lecteur choisi, « C: »
let disque = null; // dernière réponse du moteur
let programmesListe = null;
let restesListe = null;
let nettoyageEtat = null;
let famillesChoisies = new Set(['temporaires', 'navigateurs', 'plantages']);
let confirmation = null; // bouton en attente d'un second clic

// ---------- textes ----------

/** Une taille de fichiers, donnée en octets : Ko, Mo, Go ou To. */
function poids(octets) {
  if (!(octets > 0)) return '0';
  if (octets < 2 ** 20) return Math.max(1, Math.round(octets / 1024)) + ' Ko';
  if (octets < 2 ** 30) return Math.round(octets / 2 ** 20) + ' Mo';
  if (octets < 1000 * 2 ** 30) return nombre(octets / 2 ** 30) + ' Go';
  return String(Math.round((octets / 2 ** 40) * 100) / 100).replace('.', ',') + ' To';
}

const milliers = (n) => String(Math.round(n)).replace(/\B(?=(\d{3})+(?!\d))/g, '\u202F');

function boutonPetit(texte, action) {
  const bouton = creer('button', 'bouton petit', texte);
  bouton.type = 'button';
  bouton.addEventListener('click', (e) => { e.stopPropagation(); action(bouton); });
  return bouton;
}

/** Un bouton qui demande un second clic avant d'agir : pas de geste irréversible par mégarde. */
function boutonConfirme(texte, question, action) {
  return boutonPetit(texte, (bouton) => {
    if (confirmation === bouton) {
      confirmation = null;
      bouton.textContent = texte;
      action(bouton);
      return;
    }
    if (confirmation) confirmation.textContent = confirmation.dataset.texte;
    confirmation = bouton;
    bouton.dataset.texte = texte;
    bouton.textContent = question;
    setTimeout(() => {
      if (confirmation === bouton) { confirmation = null; bouton.textContent = texte; }
    }, 4000);
  });
}

async function tenter(action) {
  try {
    return await action();
  } catch (e) {
    alerter(String(e));
    return undefined;
  }
}

// ---------- ce qui pèse ----------

function lecteurChoisi() {
  const lecteurs = (disque && disque.lecteurs) || [];
  return lecteurs.find((l) => l.lecteur === disqueLecteur) || lecteurs.find((l) => l.systeme) || lecteurs[0] || null;
}

/** L'analyse en mémoire est-elle celle du lecteur choisi ? */
const analyseDuChoix = () => !!disque && disque.lecteur === disqueLecteur;

function dessinerLecteurs() {
  const boite = element('disque-lecteurs');
  boite.replaceChildren(...disque.lecteurs.map((l) => {
    const bouton = creer('button', '', l.lecteur);
    bouton.type = 'button';
    bouton.setAttribute('aria-pressed', String(l.lecteur === disqueLecteur));
    bouton.addEventListener('click', () => {
      disqueLecteur = l.lecteur;
      disqueNoms = [];
      rafraichirDisque();
    });
    return bouton;
  }));
}

function dessinerCartesDisque() {
  const l = lecteurChoisi();
  if (!l) return;
  const utilise = l.total - l.libre;
  const part = Math.round((utilise / l.total) * 100);
  element('disque-titre').textContent = 'Disque ' + l.lecteur;
  element('disque-utilise').textContent = poids(utilise);
  element('disque-jauge').style.width = part + '%';
  element('disque-jauge').className = part >= 85 ? 'plein' : '';
  element('disque-note').textContent = 'utilisés sur ' + poids(l.total) + ' · ' + part + ' %';
  element('disque-libre').textContent = poids(l.libre);
  element('disque-libre-note').textContent = part >= 90 ? 'il reste peu de place' : '';
  const mien = analyseDuChoix();
  const compte = mien && (disque.en_cours || disque.analyse);
  element('disque-fichiers').textContent = compte ? milliers(disque.fichiers_vus) : '—';
  element('disque-fichiers-note').textContent = !compte ? 'pas encore analysé'
    : disque.en_cours ? poids(disque.octets_vus) + ' lus, analyse en cours' : poids(disque.octets_vus) + ' en tout';
  const premier = mien && disque.dossier && disque.dossier.enfants[0];
  element('disque-gros').textContent = premier ? premier.nom : '—';
  element('disque-gros-note').textContent = premier ? poids(premier.taille) + (premier.nature ? ' · ' + premier.nature.split(' · ')[0] : '') : '';
}

function dessinerEtatDisque() {
  const bouton = element('disque-analyser');
  const mien = analyseDuChoix();
  let texte = '';
  if (disque.en_cours) {
    texte = 'Analyse de ' + disque.lecteur + ' en cours : ' + milliers(disque.fichiers_vus) + ' fichiers';
  } else if (mien && disque.analyse) {
    texte = 'Analysé à ' + heure(new Date(disque.date)) + ', en ' + Math.max(1, Math.round(disque.duree)) + ' s';
  }
  element('disque-etat').textContent = texte;
  bouton.disabled = disque.en_cours;
  bouton.textContent = disque.en_cours ? 'Analyse en cours…' : mien && disque.analyse ? 'Relancer l\'analyse' : 'Analyser ' + (disqueLecteur || '');
  bouton.classList.toggle('principal', !disque.en_cours && !(mien && disque.analyse));
}

function dessinerFil() {
  const fil = element('disque-fil');
  const morceaux = [disqueLecteur || '', ...disqueNoms];
  fil.replaceChildren(...morceaux.flatMap((nom, rang) => {
    const dernier = rang === morceaux.length - 1;
    const e = dernier ? creer('strong', '', nom) : creer('button', '', nom);
    if (!dernier) {
      e.type = 'button';
      e.addEventListener('click', () => { disqueNoms = disqueNoms.slice(0, rang); rafraichirDisque(); });
    }
    return rang === 0 ? [e] : [creer('span', '', '›'), e];
  }));
  element('disque-parent').disabled = disqueNoms.length === 0;
}

function creerLigneDisque(enfant, total) {
  const rangee = creer('div', 'rangee');
  const caseNom = creer('div', 'nom');
  const icone = dessin(enfant.dossier ? DESSIN_DOSSIER : DESSIN_FICHIER);
  if (enfant.dossier) icone.classList.add('dossier');
  const entrer = () => { disqueNoms = [...disqueNoms, enfant.nom]; rafraichirDisque(); };
  if (enfant.ouvrable) {
    const nom = creer('button', '', enfant.nom);
    nom.type = 'button';
    nom.title = enfant.nom + ' : voir son contenu';
    nom.addEventListener('click', (e) => { e.stopPropagation(); entrer(); });
    caseNom.append(icone, nom);
    rangee.classList.add('ouvrable');
    rangee.addEventListener('click', (e) => { if (!e.target.closest('button')) entrer(); });
  } else {
    const nom = creer('span', '', enfant.nom);
    nom.title = enfant.nom;
    caseNom.append(icone, nom);
  }
  const part = creer('div', 'part');
  const plein = creer('i');
  plein.style.width = (total > 0 ? Math.max(1, Math.round((enfant.taille / total) * 100)) : 0) + '%';
  part.append(plein);
  const casePart = creer('div');
  casePart.append(part);
  const nature = creer('div', 'nature');
  if (enfant.nature) {
    nature.append(creer('span', enfant.ton, enfant.nature));
    nature.title = enfant.nature;
  }
  const actions = creer('div', 'actions');
  actions.append(boutonPetit('Ouvrir', () => tenter(() => invoquer('voir_dossier', { chemin: enfant.chemin }))));
  if (enfant.supprimable) {
    const jeter = boutonPetit('', async () => {
      const fait = await tenter(() => invoquer('jeter', { chemin: enfant.chemin }));
      if (fait) {
        rangee.remove();
        element('disque-etat').textContent = 'Envoyé à la Corbeille. Relancez l\'analyse pour mettre les tailles à jour.';
      }
    });
    jeter.classList.add('icone');
    jeter.setAttribute('aria-label', 'Envoyer ' + enfant.nom + ' à la Corbeille');
    jeter.title = 'Envoyer à la Corbeille';
    jeter.append(dessin(DESSIN_CORBEILLE));
    actions.append(jeter);
  }
  rangee.append(caseNom, creer('div', 'chiffre', poids(enfant.taille)), casePart, nature, actions);
  return rangee;
}

function dessinerPoids() {
  dessinerLecteurs();
  dessinerCartesDisque();
  dessinerEtatDisque();
  dessinerFil();
  const lignes = element('disque-lignes');
  const vide = element('disque-vide');
  const dossier = analyseDuChoix() ? disque.dossier : null;
  element('disque-total').textContent = dossier ? poids(dossier.taille) + ' dans ce dossier' : '';
  if (!dossier) {
    lignes.replaceChildren();
    vide.hidden = false;
    vide.textContent = disque.en_cours
      ? 'Goulot parcourt le disque en arrière-plan, sans rien modifier. Le résultat s\'affichera ici.'
      : 'Cliquez sur « Analyser » : Goulot parcourt le disque en arrière-plan, sans rien modifier. Comptez une à deux minutes pour un disque bien rempli.';
    return;
  }
  vide.hidden = dossier.enfants.length > 0 || dossier.autres > 0;
  vide.textContent = 'Ce dossier est vide.';
  const rangees = dossier.enfants.map((enfant) => creerLigneDisque(enfant, dossier.taille));
  if (dossier.autres > 0) {
    const reste = creer('div', 'rangee');
    reste.append(creer('div', 'nom', pluriel(dossier.autres, 'autre élément plus petit', 'autres éléments plus petits')),
      creer('div', 'chiffre', poids(dossier.taille_autres)), creer('div'), creer('div'), creer('div'));
    rangees.push(reste);
  }
  if (dossier.illisibles > 0) {
    const refus = creer('div', 'rangee');
    refus.append(creer('div', 'nom', pluriel(dossier.illisibles, 'dossier que Windows refuse de laisser lire', 'dossiers que Windows refuse de laisser lire')),
      creer('div', 'chiffre', '—'), creer('div'), creer('div'), creer('div'));
    rangees.push(refus);
  }
  lignes.replaceChildren(...rangees);
}

async function rafraichirDisque() {
  let recu = await tenter(() => invoquer('disque', { noms: disqueNoms }));
  if (!recu) return;
  if (disqueLecteur === null) {
    const systeme = recu.lecteurs.find((l) => l.systeme) || recu.lecteurs[0];
    disqueLecteur = recu.lecteur || (systeme ? systeme.lecteur : null);
  }
  // Le dossier affiché n'existe plus dans l'analyse (nouvelle analyse, fenêtre rouverte) : retour à la racine.
  if (recu.analyse && !recu.dossier && disqueNoms.length > 0) {
    disqueNoms = [];
    recu = (await tenter(() => invoquer('disque', { noms: [] }))) || recu;
  }
  disque = recu;
  dessinerPoids();
}

element('disque-analyser').addEventListener('click', async () => {
  disqueNoms = [];
  await tenter(() => invoquer('disque_analyser', { lecteur: disqueLecteur }));
  rafraichirDisque();
});
element('disque-parent').addEventListener('click', () => { disqueNoms = disqueNoms.slice(0, -1); rafraichirDisque(); });

// ---------- programmes et restes ----------

function dessinerProgrammes() {
  const lignes = element('programmes-lignes');
  const vide = element('programmes-vide');
  if (!programmesListe) {
    lignes.replaceChildren();
    vide.hidden = false;
    vide.textContent = 'Lecture de la liste de Windows…';
    return;
  }
  const cherche = element('programmes-recherche').value.trim().toLowerCase();
  const montres = programmesListe.filter((p) => !cherche || (p.nom + ' ' + p.editeur).toLowerCase().includes(cherche));
  element('programmes-compte').textContent = pluriel(programmesListe.length, 'programme', 'programmes') + ' · les plus gros d\'abord';
  vide.hidden = montres.length > 0;
  vide.textContent = 'Aucun programme ne correspond.';
  lignes.replaceChildren(...montres.map((p) => {
    const rangee = creer('div', 'rangee');
    const nom = creer('div', '', p.nom);
    nom.title = p.nom;
    const actions = creer('div', 'actions');
    actions.append(p.desinstallable
      ? boutonConfirme('Désinstaller', 'Confirmer ?', async () => {
        const lance = await tenter(() => invoquer('desinstaller', { cle: p.cle }).then(() => true));
        if (lance) element('programmes-compte').textContent = 'Désinstallateur de ' + p.nom + ' lancé : suivez ses écrans, puis revenez sur cet onglet.';
      })
      : boutonPetit('Via Windows', () => tenter(() => invoquer('page_windows', { page: 'applications' }))));
    rangee.append(nom, creer('div', '', p.editeur || '—'), creer('div', 'chiffre', p.octets ? poids(p.octets) : '—'),
      creer('div', 'chiffre', p.date || '—'), actions);
    return rangee;
  }));
}

function dessinerRestes() {
  const lignes = element('restes-lignes');
  const vide = element('restes-vide');
  if (!restesListe) {
    lignes.replaceChildren();
    vide.hidden = false;
    vide.textContent = 'Recherche des restes…';
    element('restes-compte').textContent = '';
    return;
  }
  element('restes-compte').textContent = restesListe.length === 0 ? ''
    : pluriel(restesListe.length, 'dossier', 'dossiers') + ' · ' + poids(restesListe.reduce((s, r) => s + r.octets, 0))
      + ' · vérifiez avant de jeter : un programme sans installateur peut y figurer';
  vide.hidden = restesListe.length > 0;
  vide.textContent = 'Aucun dossier orphelin trouvé.';
  lignes.replaceChildren(...restesListe.map((r) => {
    const rangee = creer('div', 'rangee');
    const chemin = creer('div', '', r.chemin);
    chemin.title = r.chemin;
    const actions = creer('div', 'actions');
    actions.append(
      boutonPetit('Voir', () => tenter(() => invoquer('voir_dossier', { chemin: r.chemin }))),
      boutonPetit('À la Corbeille', async () => {
        const fait = await tenter(() => invoquer('jeter_reste', { chemin: r.chemin }));
        if (fait) { restesListe = restesListe.filter((x) => x !== r); dessinerRestes(); }
      }),
    );
    rangee.append(chemin, creer('div', 'chiffre', poids(r.octets)), creer('div', '', pluriel(r.fichiers, 'fichier', 'fichiers')), actions);
    return rangee;
  }));
}

async function chargerProgrammes() {
  dessinerProgrammes();
  dessinerRestes();
  programmesListe = (await tenter(() => invoquer('programmes'))) || [];
  dessinerProgrammes();
  restesListe = (await tenter(() => invoquer('restes'))) || [];
  dessinerRestes();
}

element('programmes-recherche').addEventListener('input', dessinerProgrammes);

// ---------- nettoyage ----------

function creerCoche(nom) {
  const coche = creer('button', 'coche');
  coche.type = 'button';
  coche.setAttribute('role', 'checkbox');
  coche.setAttribute('aria-checked', String(famillesChoisies.has(nom)));
  coche.setAttribute('aria-label', 'Vider : ' + FAMILLES[nom][0]);
  const trait = dessin(DESSIN_COCHE);
  trait.setAttribute('viewBox', '0 0 12 12');
  coche.append(trait);
  coche.addEventListener('click', () => {
    if (!famillesChoisies.delete(nom)) famillesChoisies.add(nom);
    dessinerNettoyage();
  });
  return coche;
}

function creerLigneFamille(f, coche, action) {
  const [titre, explication] = FAMILLES[f.famille] || [f.famille, ''];
  const rangee = creer('div', 'rangee');
  const texte = creer('div', 'famille-texte');
  const detail = creer('span', '', explication);
  detail.title = explication;
  texte.append(creer('strong', '', titre), detail);
  const actions = creer('div', 'actions');
  if (action) actions.append(action);
  rangee.append(coche || creer('div'), texte, creer('div', 'chiffre', f.octets === null ? '…' : poids(f.octets)), actions);
  return rangee;
}

async function montrerListe(famille) {
  const fichiers = await tenter(() => invoquer('nettoyage_liste', { famille }));
  if (!fichiers) return;
  element('apercu-titre').textContent = FAMILLES[famille][0];
  element('apercu-note').textContent = fichiers.length === 0 ? 'Rien à effacer pour le moment.'
    : 'Les ' + fichiers.length + ' plus gros fichiers qui seraient effacés :';
  element('apercu-lignes').replaceChildren(...fichiers.map((f) => {
    const ligne = creer('div');
    const chemin = creer('span', '', f.chemin);
    chemin.title = f.chemin;
    ligne.append(chemin, creer('span', '', poids(f.octets)));
    return ligne;
  }));
  element('apercu').showModal();
}

function dessinerNettoyage() {
  const lignes = element('familles-lignes');
  const systeme = element('systeme-lignes');
  if (!nettoyageEtat) {
    lignes.replaceChildren(creer('p', 'vide', 'Mesure en cours…'));
    systeme.replaceChildren();
    return;
  }
  const familles = nettoyageEtat.familles;
  element('familles-compte').textContent = poids(familles.filter((f) => f.vidable).reduce((s, f) => s + f.octets, 0)) + ' en tout';
  lignes.replaceChildren(...familles.map((f) => {
    if (!f.vidable) {
      return creerLigneFamille(f, null, f.dossier ? boutonPetit('Ouvrir', () => tenter(() => invoquer('voir_dossier', { chemin: f.dossier }))) : null);
    }
    return creerLigneFamille(f, creerCoche(f.famille), f.famille === 'corbeille' ? null : boutonPetit('Liste', () => montrerListe(f.famille)));
  }));
  const mesure = nettoyageEtat.systeme;
  const connues = mesure.en_cours ? ['mises_a_jour', 'windows_temp', 'ancien_windows', 'rapports', 'pilotes'].map((famille) => ({ famille, octets: null }))
    : mesure.familles.filter((f) => f.octets > 0);
  systeme.replaceChildren(...(connues.length === 0 ? [creer('p', 'vide', 'Rien à reprendre de ce côté.')]
    : connues.map((f) => creerLigneFamille(f, null,
      f.famille === 'pilotes' && f.dossier ? boutonPetit('Ouvrir', () => tenter(() => invoquer('voir_dossier', { chemin: f.dossier }))) : null))));
  const choisies = familles.filter((f) => f.vidable && famillesChoisies.has(f.famille));
  const total = choisies.reduce((s, f) => s + f.octets, 0);
  element('nettoyage-total').textContent = poids(total);
  element('nettoyage-choix').textContent = pluriel(choisies.length, 'famille choisie', 'familles choisies') + ' sur ' + familles.filter((f) => f.vidable).length;
  element('nettoyer').disabled = choisies.length === 0 || total === 0;
}

async function chargerNettoyage() {
  dessinerNettoyage();
  const recu = await tenter(() => invoquer('nettoyage'));
  if (recu) nettoyageEtat = recu;
  dessinerNettoyage();
}

element('nettoyer').addEventListener('click', async () => {
  const bouton = element('nettoyer');
  if (bouton.dataset.attente !== 'oui') {
    bouton.dataset.attente = 'oui';
    bouton.textContent = 'Effacer pour de bon ?';
    setTimeout(() => { bouton.dataset.attente = ''; bouton.textContent = 'Nettoyer'; }, 4000);
    return;
  }
  bouton.dataset.attente = '';
  bouton.textContent = 'Nettoyage…';
  bouton.disabled = true;
  const familles = nettoyageEtat.familles.filter((f) => f.vidable && famillesChoisies.has(f.famille)).map((f) => f.famille);
  const bilan = await tenter(() => invoquer('nettoyer', { familles }));
  bouton.textContent = 'Nettoyer';
  if (bilan) {
    element('nettoyage-bilan').textContent = poids(bilan.octets) + ' repris, ' + pluriel(bilan.fichiers, 'fichier effacé', 'fichiers effacés')
      + (bilan.refus > 0 ? ', ' + pluriel(bilan.refus, 'laissé car en cours d\'utilisation', 'laissés car en cours d\'utilisation') : '') + '.';
  }
  chargerNettoyage();
});
element('nettoyage-windows').addEventListener('click', () => tenter(() => invoquer('page_windows', { page: 'stockage' })));

// ---------- les trois vues ----------

function choisirVueDisque(vue) {
  disqueVue = vue;
  for (const bouton of document.querySelectorAll('[data-disque]')) {
    bouton.setAttribute('aria-pressed', String(bouton.dataset.disque === vue));
  }
  for (const nom of ['poids', 'programmes', 'nettoyage']) element('disque-' + nom).hidden = nom !== vue;
  for (const id of ['disque-lecteurs', 'disque-etat', 'disque-analyser']) element(id).hidden = vue !== 'poids';
  element('astuce').textContent = ASTUCES_DISQUE[vue];
  if (vue === 'poids') rafraichirDisque();
  if (vue === 'programmes') chargerProgrammes();
  if (vue === 'nettoyage') chargerNettoyage();
}
for (const bouton of document.querySelectorAll('[data-disque]')) {
  bouton.addEventListener('click', () => choisirVueDisque(bouton.dataset.disque));
}

/** Appelé quand l'onglet Disque est choisi. */
function ouvrirDisque() {
  choisirVueDisque(disqueVue);
}

// Pendant une analyse ou une mesure, la page redemande où elle en est.
setInterval(() => {
  if (document.hidden || moduleActif !== 'disque') return;
  if (disqueVue === 'poids' && disque && disque.en_cours) rafraichirDisque();
  if (disqueVue === 'nettoyage' && nettoyageEtat && nettoyageEtat.systeme.en_cours) {
    // Seule la mesure du moteur est redemandée : les familles de l'utilisateur sont déjà mesurées.
    invoquer('nettoyage_systeme').then((systeme) => {
      nettoyageEtat.systeme = systeme;
      dessinerNettoyage();
    }).catch(() => {});
  }
}, 1500);
