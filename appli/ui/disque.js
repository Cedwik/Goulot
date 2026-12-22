// Onglet Disque : ce qui pèse, les programmes installés et leurs restes, le nettoyage.
// La page ne fait qu'afficher : les tailles viennent du moteur, et toute suppression
// est revérifiée par Goulot avant d'être faite.
'use strict';

const ASTUCES_DISQUE = {
  poids: 'Supprimer envoie à la Corbeille, après un second clic de confirmation. Ce qui appartient à Windows est protégé.',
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
  corbeille: ['Corbeille', 'Plus de récupération ensuite. Ce que vous avez déjà jeté ; Windows demandera confirmation.'],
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
let programmesErreur = false;
let restesErreur = false;
let nettoyageErreur = false;
let nettoyageEnCours = false;
let confirmation = null; // bouton en attente d'un second clic, avec de quoi le remettre au repos
let jetes = new Set(); // chemins envoyés à la Corbeille depuis la dernière analyse
let jetesAnalyse = null; // date de l'analyse à laquelle `jetes` se rapporte
let disqueTour = 0; // numéro de la dernière demande de chaque vue : une réponse plus ancienne est ignorée
let programmesTour = 0;
let nettoyageTour = 0;
let aRelire = false; // un désinstallateur a été lancé : la liste est relue au retour sur la fenêtre

/** Délai pendant lequel un bouton tout juste armé ignore les clics : un double clic ne confirme rien. */
const DELAI_CONFIRMATION = 800;
/** Un bouton armé retombe au repos tout seul après ce temps. */
const DUREE_CONFIRMATION = 6000;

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

/**
 * Lance l'action d'un bouton, une seule à la fois : tant qu'elle n'a pas répondu,
 * les clics suivants sont ignorés et le bouton est montré occupé.
 */
async function executer(bouton, action) {
  if (bouton.getAttribute('aria-busy') === 'true') return;
  bouton.setAttribute('aria-busy', 'true');
  try {
    await action(bouton);
  } finally {
    bouton.removeAttribute('aria-busy');
  }
}

function boutonPetit(texte, action) {
  const bouton = creer('button', 'bouton petit', texte);
  bouton.type = 'button';
  bouton.addEventListener('click', (e) => { e.stopPropagation(); executer(bouton, action); });
  return bouton;
}

/** Remet au repos le bouton en attente d'un second clic, s'il y en a un. */
function desarmer() {
  if (!confirmation) return;
  const { bouton, repos, minuterie } = confirmation;
  confirmation = null;
  clearTimeout(minuterie);
  bouton.classList.remove('arme');
  bouton.replaceChildren(...repos);
}

/**
 * Demande un second clic avant d'agir : pas de geste irréversible par mégarde.
 * Le second clic ne compte qu'après un court délai, pour qu'un double clic ou une
 * touche restée enfoncée ne confirme rien, et le bouton armé change d'aspect.
 * `question` : le texte du bouton armé, ou une fonction qui le donne.
 */
function deuxClics(bouton, question, action) {
  bouton.addEventListener('keydown', (e) => { if (e.repeat) e.preventDefault(); });
  bouton.addEventListener('click', (e) => {
    e.stopPropagation();
    if (bouton.getAttribute('aria-busy') === 'true') return;
    if (confirmation && confirmation.bouton === bouton) {
      if (performance.now() - confirmation.depuis < DELAI_CONFIRMATION || e.detail > 1) return;
      desarmer();
      executer(bouton, action);
      return;
    }
    desarmer();
    const repos = [...bouton.childNodes];
    bouton.replaceChildren(typeof question === 'function' ? question() : question);
    bouton.classList.add('arme');
    confirmation = { bouton, repos, depuis: performance.now(), minuterie: setTimeout(() => { if (confirmation && confirmation.bouton === bouton) desarmer(); }, DUREE_CONFIRMATION) };
  });
  return bouton;
}

function boutonConfirme(texte, question, action) {
  const bouton = creer('button', 'bouton petit', texte);
  bouton.type = 'button';
  return deuxClics(bouton, question, action);
}

// Échap, ou un clic ailleurs, annule une confirmation en attente.
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') desarmer(); });
document.addEventListener('click', (e) => { if (confirmation && !confirmation.bouton.contains(e.target)) desarmer(); }, true);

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
  const part = l.total > 0 ? Math.min(100, Math.max(0, Math.round((utilise / l.total) * 100))) : 0;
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
    nom.title = net(enfant.nom) + ' : voir son contenu';
    nom.addEventListener('click', (e) => { e.stopPropagation(); entrer(); });
    caseNom.append(icone, nom);
    rangee.classList.add('ouvrable');
    rangee.addEventListener('click', (e) => { if (!e.target.closest('button')) entrer(); });
  } else {
    const nom = creer('span', '', enfant.nom);
    nom.title = net(enfant.nom);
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
    const jeter = boutonConfirme('', 'Jeter ?', async () => {
      const fait = await tenter(() => invoquer('jeter', { chemin: enfant.chemin }));
      if (fait) {
        jetes.add(enfant.chemin);
        retirerJetes(disque && disque.dossier);
        dessinerPoids();
        element('disque-etat').textContent = 'Envoyé à la Corbeille. Relancez l\'analyse pour mettre les tailles à jour.';
      }
    });
    jeter.classList.add('icone');
    jeter.setAttribute('aria-label', 'Envoyer ' + net(enfant.nom) + ' à la Corbeille');
    jeter.title = 'Envoyer à la Corbeille';
    jeter.append(dessin(DESSIN_CORBEILLE));
    actions.append(jeter);
  }
  rangee.append(caseNom, creer('div', 'chiffre', poids(enfant.taille)), casePart, nature, actions);
  return rangee;
}

/** Retire d'un dossier reçu du moteur ce qui a été jeté depuis l'analyse : le moteur ne le sait pas. */
function retirerJetes(dossier) {
  if (!dossier) return;
  const partis = dossier.enfants.filter((enfant) => jetes.has(enfant.chemin));
  if (partis.length === 0) return;
  dossier.enfants = dossier.enfants.filter((enfant) => !jetes.has(enfant.chemin));
  dossier.taille = Math.max(0, dossier.taille - partis.reduce((s, enfant) => s + enfant.taille, 0));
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
  const tour = ++disqueTour;
  let recu = await tenter(() => invoquer('disque', { noms: disqueNoms }));
  // Une demande plus récente est partie entre-temps : cette réponse n'est plus la bonne.
  if (!recu || tour !== disqueTour) return;
  if (disqueLecteur === null) {
    const systeme = recu.lecteurs.find((l) => l.systeme) || recu.lecteurs[0];
    disqueLecteur = recu.lecteur || (systeme ? systeme.lecteur : null);
  }
  // Le dossier affiché n'existe plus dans l'analyse (nouvelle analyse, fenêtre rouverte) : retour à la racine.
  if (recu.analyse && !recu.dossier && disqueNoms.length > 0) {
    disqueNoms = [];
    recu = (await tenter(() => invoquer('disque', { noms: [] }))) || recu;
    if (tour !== disqueTour) return;
  }
  // Une nouvelle analyse a tout recompté : ce qui avait été jeté n'y figure plus.
  const analyse = recu.lecteur + ' ' + recu.date;
  if (analyse !== jetesAnalyse) {
    jetesAnalyse = analyse;
    jetes = new Set();
  }
  retirerJetes(recu.dossier);
  disque = recu;
  dessinerPoids();
}

element('disque-analyser').addEventListener('click', () => executer(element('disque-analyser'), async () => {
  disqueNoms = [];
  await tenter(() => invoquer('disque_analyser', { lecteur: disqueLecteur }));
  await rafraichirDisque();
}));
element('disque-parent').addEventListener('click', () => { disqueNoms = disqueNoms.slice(0, -1); rafraichirDisque(); });

// ---------- programmes et restes ----------

function dessinerProgrammes() {
  const lignes = element('programmes-lignes');
  const vide = element('programmes-vide');
  if (!programmesListe) {
    lignes.replaceChildren();
    vide.hidden = false;
    vide.textContent = programmesErreur ? 'La liste de Windows n\'a pas pu être lue. Revenez sur cet onglet pour réessayer.' : 'Lecture de la liste de Windows…';
    element('programmes-compte').textContent = '';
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
    nom.title = net(p.nom);
    const actions = creer('div', 'actions');
    actions.append(p.desinstallable
      ? boutonConfirme('Désinstaller', 'Confirmer ?', async () => {
        const lance = await tenter(() => invoquer('desinstaller', { cle: p.cle }).then(() => true));
        if (lance) {
          aRelire = true;
          element('programmes-compte').textContent = 'Désinstallateur de ' + p.nom + ' lancé : suivez ses écrans, puis revenez ici.';
        }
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
    vide.textContent = restesErreur ? 'La recherche des restes n\'a pas abouti.' : 'Recherche des restes…';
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
    chemin.title = net(r.chemin);
    const actions = creer('div', 'actions');
    actions.append(
      boutonPetit('Voir', () => tenter(() => invoquer('voir_dossier', { chemin: r.chemin }))),
      boutonConfirme('À la Corbeille', 'Jeter ce dossier ?', async () => {
        const fait = await tenter(() => invoquer('jeter_reste', { chemin: r.chemin }));
        // La liste a pu être relue entre-temps : le dossier jeté se reconnaît à son chemin.
        if (fait && restesListe) { restesListe = restesListe.filter((x) => x.chemin !== r.chemin); dessinerRestes(); }
      }),
    );
    rangee.append(chemin, creer('div', 'chiffre', poids(r.octets)), creer('div', '', pluriel(r.fichiers, 'fichier', 'fichiers')), actions);
    return rangee;
  }));
}

async function chargerProgrammes() {
  const tour = ++programmesTour;
  aRelire = false;
  dessinerProgrammes();
  dessinerRestes();
  const programmes = await tenter(() => invoquer('programmes'));
  if (tour !== programmesTour) return;
  // Une erreur n'est pas une liste vide : elle se dit.
  programmesErreur = !programmes;
  if (programmes) programmesListe = programmes;
  dessinerProgrammes();
  const restes = await tenter(() => invoquer('restes'));
  if (tour !== programmesTour) return;
  restesErreur = !restes;
  if (restes) restesListe = restes;
  dessinerRestes();
}

// Au retour sur la fenêtre après un désinstallateur, la liste est relue.
window.addEventListener('focus', () => {
  if (aRelire && moduleActif === 'disque' && disqueVue === 'programmes' && !confirmation) chargerProgrammes();
});

element('programmes-recherche').addEventListener('input', dessinerProgrammes);

// ---------- nettoyage ----------

function creerCoche(nom) {
  const coche = creer('button', 'coche');
  coche.type = 'button';
  coche.setAttribute('role', 'checkbox');
  coche.setAttribute('aria-checked', String(famillesChoisies.has(nom)));
  coche.setAttribute('aria-label', 'Vider : ' + titreFamille(nom));
  const trait = dessin(DESSIN_COCHE);
  trait.setAttribute('viewBox', '0 0 12 12');
  coche.append(trait);
  coche.addEventListener('click', (e) => {
    e.stopPropagation();
    if (nettoyageEnCours) return;
    // Le choix change : une confirmation en attente ne vaut plus.
    desarmer();
    if (!famillesChoisies.delete(nom)) famillesChoisies.add(nom);
    dessinerNettoyage();
    const nouvelle = [...document.querySelectorAll('#familles-lignes .coche')].find((c) => c.getAttribute('aria-label') === coche.getAttribute('aria-label'));
    if (nouvelle) nouvelle.focus();
  });
  return coche;
}

/** Le texte d'une famille ; une famille que la page ne connaît pas garde son nom. */
const texteFamille = (nom) => (Object.hasOwn(FAMILLES, nom) ? FAMILLES[nom] : [String(nom), '']);
const titreFamille = (nom) => texteFamille(nom)[0];

function creerLigneFamille(f, coche, action) {
  const [titre, explication] = texteFamille(f.famille);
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
  element('apercu-titre').textContent = titreFamille(famille);
  element('apercu-note').textContent = fichiers.length === 0 ? 'Rien à effacer pour le moment.'
    : fichiers.length === 1 ? 'Le seul fichier qui serait effacé :' : 'Les ' + fichiers.length + ' plus gros fichiers qui seraient effacés :';
  element('apercu-lignes').replaceChildren(...fichiers.map((f) => {
    const ligne = creer('div');
    const chemin = creer('span', '', f.chemin);
    chemin.title = net(f.chemin);
    ligne.append(chemin, creer('span', '', poids(f.octets)));
    return ligne;
  }));
  element('apercu').showModal();
}

function dessinerNettoyage() {
  const lignes = element('familles-lignes');
  const systeme = element('systeme-lignes');
  if (!nettoyageEtat) {
    lignes.replaceChildren(creer('p', 'vide', nettoyageErreur ? 'La mesure n\'a pas pu être faite. Revenez sur cet onglet pour réessayer.' : 'Mesure en cours…'));
    systeme.replaceChildren();
    element('nettoyer').disabled = true;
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
  element('nettoyer').disabled = nettoyageEnCours || choisies.length === 0 || total === 0;
}

async function chargerNettoyage() {
  const tour = ++nettoyageTour;
  dessinerNettoyage();
  const recu = await tenter(() => invoquer('nettoyage'));
  if (tour !== nettoyageTour) return;
  nettoyageErreur = !recu;
  if (recu) nettoyageEtat = recu;
  dessinerNettoyage();
}

/** Les familles cochées que Goulot sait vider, et ce qu'elles pèsent. */
function choixDuNettoyage() {
  const choisies = nettoyageEtat ? nettoyageEtat.familles.filter((f) => f.vidable && famillesChoisies.has(f.famille)) : [];
  return { familles: choisies.map((f) => f.famille), octets: choisies.reduce((s, f) => s + f.octets, 0) };
}

// Le premier clic fige ce qui sera effacé et l'annonce ; changer une case annule tout.
let nettoyageArme = null;
deuxClics(element('nettoyer'), () => {
  nettoyageArme = choixDuNettoyage();
  return 'Effacer ' + poids(nettoyageArme.octets) + ' pour de bon ?';
}, async (bouton) => {
  const choix = nettoyageArme;
  nettoyageArme = null;
  if (!choix || choix.familles.length === 0 || nettoyageEnCours) return;
  // Un seul nettoyage à la fois : le bouton reste éteint jusqu'à la réponse, quoi que la page redessine.
  nettoyageEnCours = true;
  bouton.textContent = 'Nettoyage…';
  bouton.disabled = true;
  element('nettoyage-bilan').textContent = '';
  const bilan = await tenter(() => invoquer('nettoyer', { familles: choix.familles }));
  nettoyageEnCours = false;
  bouton.textContent = 'Nettoyer';
  if (bilan) {
    element('nettoyage-bilan').textContent = poids(bilan.octets) + ' repris, ' + pluriel(bilan.fichiers, 'fichier effacé', 'fichiers effacés')
      + (bilan.refus > 0 ? ', ' + pluriel(bilan.refus, 'laissé car en cours d\'utilisation', 'laissés car en cours d\'utilisation') : '') + '.';
  }
  await chargerNettoyage();
});
element('nettoyage-windows').addEventListener('click', () => tenter(() => invoquer('page_windows', { page: 'stockage' })));

// ---------- les trois vues ----------

function choisirVueDisque(vue) {
  // Changer de vue annule une confirmation en attente.
  desarmer();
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
      if (!nettoyageEtat) return;
      nettoyageEtat.systeme = systeme;
      // Le redessin remplace les boutons : pas pendant qu'on est en train de cliquer dessus.
      if (!confirmation) dessinerNettoyage();
    }).catch(() => {});
  }
}, 1500);
