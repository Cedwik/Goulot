// Faux cœur pour contrôler l'interface dans un navigateur, sans Windows.
// N'est jamais embarqué dans goulot.exe.
(() => {
  const limites = new Map([['lm studio.exe', { ko: 30000, en_service: true }], ['steam.exe', { ko: 5000, en_service: false }]]);
  let pc = null, enMbit = false, demarrage = false, tour = 0;
  const base = [
    ['lm studio.exe', 11800000, 96000], ['steam.exe', 640000, 38000], ['chrome.exe', 120000, 110000],
    ['spotify.exe', 40000, 0], ['svchost.exe', 13000, 66000], ['vigiebar.exe', 1200, 400],
    ['claude.exe', 300, 500], ['discord.exe', 0, 0], ['bdservicehost.exe', 0, 0],
    ['crossdeviceservice.exe', 0, 0], ['un nom de programme vraiment très long pour voir.exe', 0, 0],
    ['<b>balise</b>.exe', 0, 0],
  ];
  window.__appels = [];
  const invoke = async (commande, p) => {
    window.__appels.push([commande, p]);
    if (commande === 'etat') {
      tour++;
      const lignes = base.map(([nom, recu, envoye]) => {
        const l = limites.get(nom);
        const vague = 0.75 + 0.25 * Math.sin(tour / 2 + nom.length);
        return { nom, recu: Math.round(recu * vague), envoye: Math.round(envoye * vague), ko: l ? l.ko : null, en_service: l ? l.en_service : false };
      }).sort((a, b) => (b.recu + b.envoye) - (a.recu + a.envoye) || a.nom.localeCompare(b.nom));
      return { version: '1.0.0', construction: '5', date: '2026-12-18T19:40:00Z', erreur: window.__erreur || null, en_mbit: enMbit, demarrage, pc, lignes };
    }
    if (commande === 'limiter') {
      if (p.ko !== null && (p.ko < 10 || p.ko > 1000000)) throw 'Débit refusé.';
      if (p.nom === '*') pc = p.ko === null ? null : { ko: p.ko, en_service: true };
      else if (p.ko === null) limites.delete(p.nom); else limites.set(p.nom, { ko: p.ko, en_service: true });
    }
    if (commande === 'activer') { const l = p.nom === '*' ? pc : limites.get(p.nom); if (l) l.en_service = p.actif; }
    if (commande === 'unite') enMbit = p.mbit;
    if (commande === 'demarrage') demarrage = p.actif;
    if (commande === 'icone') {
      if (p.nom !== 'chrome.exe') return null;
      const o = new Uint8Array(4096);
      for (let i = 0; i < 1024; i++) o.set([242, 193, 78, ((i % 32) - 16) ** 2 + ((i >> 5) - 16) ** 2 < 220 ? 255 : 0], i * 4);
      return btoa(String.fromCharCode(...o));
    }
    return null;
  };
  window.__TAURI__ = { core: { invoke } };
})();
