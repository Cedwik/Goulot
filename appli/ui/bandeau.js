// Le bandeau de Goulot : les valeurs choisies, relues toutes les deux secondes.
// Il ne fait qu'afficher ce que le moteur lui donne, et reste aussi léger que possible.
'use strict';

const invoquer = (commande, parametres) => window.__TAURI__.core.invoke(commande, parametres);
const GO = 2 ** 30;
const MO = 2 ** 20;
const SIGLES = { recu: '↓', envoye: '↑', ram: 'RAM', vram: 'VRAM', processeur: 'CPU', gpu: 'GPU', disque: 'Disque', watts: '≈' };
let largeur = 0;
let texte = '';
let pannes = 0;

function nombre(valeur) {
  const arrondi = Math.round(valeur * 10) / 10;
  return (Number.isInteger(arrondi) ? String(arrondi) : arrondi.toFixed(1)).replace('.', ',');
}

function ecrire(v, enMbit) {
  const n = Number(v.nombre);
  if (v.nombre === null || !Number.isFinite(n)) return '—';
  switch (v.valeur) {
    case 'ram':
    case 'vram': {
      const part = v.total > 0 ? ' · ' + Math.round((n / v.total) * 100) + ' %' : '';
      return (n >= GO ? nombre(n / GO) + ' Go' : Math.round(n / MO) + ' Mo') + part;
    }
    case 'processeur':
    case 'gpu':
      return nombre(n) + ' %';
    case 'watts':
      return (n >= 10 ? Math.round(n) : nombre(n)) + ' W';
    case 'disque':
      return n < 1e6 ? Math.round(n / 1000) + ' Ko/s' : nombre(n / 1e6) + ' Mo/s';
    default: {
      const [quantite, petit, grand] = enMbit ? [n * 8, 'kbit/s', 'Mbit/s'] : [n, 'Ko/s', 'Mo/s'];
      return quantite < 1e6 ? Math.round(quantite / 1000) + ' ' + petit : nombre(quantite / 1e6) + ' ' + grand;
    }
  }
}

function morceau(classe, contenu, balise = 'span') {
  const e = document.createElement(balise);
  e.className = classe;
  e.textContent = contenu;
  return e;
}

async function rafraichir() {
  let recu;
  try {
    recu = await invoquer('bandeau');
  } catch (_) {
    // Moteur absent : il est relancé tout seul. Après trois tours sans réponse, on le dit
    // plutôt que de laisser des valeurs figées.
    pannes += 1;
    if (pannes === 3) {
      texte = '';
      document.getElementById('valeurs').replaceChildren(morceau('vide', 'Moteur arrêté : ouvrez Goulot'));
    }
    return;
  }
  pannes = 0;
  const valeurs = Array.isArray(recu.valeurs) ? recu.valeurs : [];
  const lignes = valeurs.map((v) => [
    v.valeur, v.nom === '*' ? 'PC' : String(v.nom).replace(/\.exe$/, ''), SIGLES[v.valeur] || '', ecrire(v, recu.en_mbit),
  ]);
  const nouveau = JSON.stringify(lignes);
  if (nouveau !== texte) {
    texte = nouveau;
    const boite = document.getElementById('valeurs');
    boite.replaceChildren(...(lignes.length
      ? lignes.map(([classe, qui, quoi, chiffre]) => {
        const e = morceau('valeur ' + classe, '');
        e.append(morceau('qui', qui), morceau('quoi', quoi), morceau('', chiffre, 'strong'));
        return e;
      })
      : [morceau('vide', 'Bandeau vide : choisissez des valeurs dans Goulot')]));
  }
  // La fenêtre prend la largeur de son contenu.
  const mesure = Math.ceil(document.getElementById('bandeau').getBoundingClientRect().width);
  if (mesure !== largeur) {
    largeur = mesure;
    invoquer('bandeau_taille', { largeur: mesure, hauteur: 30 });
  }
}

// Glisser déplace le bandeau ; un double-clic ou un clic droit ouvre Goulot.
document.getElementById('bandeau').addEventListener('mousedown', (e) => {
  if (e.button !== 0 || e.target.closest('button')) return;
  invoquer('fenetre', { action: e.detail === 2 ? 'ouvrir' : 'deplacer' });
});
window.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  invoquer('fenetre', { action: 'ouvrir' });
});
document.getElementById('masquer').addEventListener('click', () => invoquer('bandeau_visible', { actif: false }));

setInterval(() => { if (!document.hidden) rafraichir(); }, 2000);
document.addEventListener('visibilitychange', () => { if (!document.hidden) rafraichir(); });
rafraichir();
