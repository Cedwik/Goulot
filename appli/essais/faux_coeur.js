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
  // Onglet Mémoire : nom, RAM (Mo), VRAM (Mo), coïncidences avec l'ouverture d'un outil de contrôle.
  const memoire = [
    ['lm studio.exe', 6349, 8602, 0], ['wow.exe', 4915, 1126, 0], ['chrome.exe', 3174, 307, 0],
    ['winhelper32.exe', 1946, 0, 2], ['bdservicehost.exe', 614, 0, 0], ['discord.exe', 512, 102, 0],
    ['explorer.exe', 307, 102, 0], ['svchost.exe', 300, 0, 1], ['spotify.exe', 205, 0, 0], ['goulot.exe', 14, 0, 0],
    ['un nom de programme vraiment très long pour voir.exe', 9, 0, 0], ['<b>balise</b>.exe', 8, 0, 0],
  ];
  const seuils = new Map([['lm studio.exe', 12288], ['chrome.exe', 2048]]);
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
    if (commande === 'memoire') {
      const GO = 2 ** 30, MO = 2 ** 20;
      const lignes = memoire.map(([nom, ram, vram, coincidences]) => {
        const seuil = seuils.has(nom) ? seuils.get(nom) : null;
        const ligne = { nom, ram: ram * MO, vram: vram * MO, seuil, depasse: seuil !== null && ram > seuil, coincidences };
        if (p.courbes) ligne.courbe = Array.from({ length: nom === 'wow.exe' ? 12 : 60 }, (_, i) => Math.round(ram * (0.6 + 0.4 * i / 60)));
        return ligne;
      });
      const reponse = { ram_utilisee: 18.5 * GO, ram_totale: 32 * GO, vram_utilisee: 9.6 * GO, vram_totale: window.__sansCarte ? null : 12 * GO,
        ecart: 0.4 * GO, ecart_hausse: 0, propre: { ram: 14 * MO, processeur: 0.2 }, lignes };
      if (window.__sansCarte) { reponse.vram_utilisee = 0; for (const l of lignes) l.vram = 0; }
      if (p.courbes) reponse.courbe = Array.from({ length: 60 }, (_, i) => [17000 + i * 30, i < 20 ? 1200 : 9800]);
      return reponse;
    }
    if (commande === 'detail') {
      const trouve = memoire.find((m) => m[0] === p.nom);
      if (!trouve) throw 'Ce programme n\u2019est plus suivi.';
      const [nom, ram, vram, coincidences] = trouve;
      const MO = 2 ** 20;
      const serie = (n) => Array.from({ length: n }, (_, i) => [Math.round(i < n / 3 ? ram * 0.3 : ram), Math.round(i < n / 3 ? vram * 0.1 : vram)]);
      return { nom, ram: ram * MO, vram: vram * MO, processeur: 3.5, processus: 2, debut: Date.now() - 5400000,
        pic_ram: ram * 1.05 * MO, pic_vram: vram * MO, seuil: seuils.has(nom) ? seuils.get(nom) : null, coincidences,
        raison: coincidences ? 'processeur passé de 38 % à 0 % à l\u2019ouverture d\u2019un outil de contrôle' : null,
        heure: serie(60), jour: serie(8), semaine: [], chemin: nom === 'svchost.exe' ? null : 'C:\\Program Files\\Essai\\' + nom };
    }
    if (commande === 'seuil') {
      if (p.mo !== null && (p.mo < 100 || p.mo > 1000000)) throw 'Seuil refusé.';
      if (p.mo === null) seuils.delete(p.nom); else seuils.set(p.nom, p.mo);
    }
    return null;
  };
  window.__TAURI__ = { core: { invoke } };
})();
