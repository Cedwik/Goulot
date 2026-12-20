"""Contrôle de l'interface dans Chrome, avec le faux cœur et la même politique de sécurité
que dans goulot.exe. Usage : python3 voir.py <dossier des captures>"""
import http.server, json, pathlib, sys, threading
from playwright.sync_api import sync_playwright

ici = pathlib.Path(__file__).resolve().parent
ui = ici.parent / "ui"
csp = json.loads((ici.parent / "tauri.conf.json").read_text())["app"]["security"]["csp"]
sortie = pathlib.Path(sys.argv[1]); sortie.mkdir(parents=True, exist_ok=True)

class Service(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k): super().__init__(*a, directory=str(ui), **k)
    def end_headers(self):
        self.send_header("Content-Security-Policy", csp); super().end_headers()
    def log_message(self, *a): pass
    def do_GET(self):
        # Chrome réclame une icône de page ; goulot.exe n'en a pas besoin.
        if self.path == "/favicon.ico":
            self.send_response(204); self.end_headers(); return
        super().do_GET()

serveur = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Service)
threading.Thread(target=serveur.serve_forever, daemon=True).start()
adresse = f"http://127.0.0.1:{serveur.server_port}/index.html"
echecs = []
def verifier(condition, texte):
    print(("ok    " if condition else "ECHEC ") + texte)
    if not condition: echecs.append(texte)

with sync_playwright() as p:
    nav = p.chromium.launch(channel="chrome")
    for largeur, hauteur in [(1152, 724), (900, 560), (1600, 900)]:
        page = nav.new_page(viewport={"width": largeur, "height": hauteur})
        erreurs = []
        page.on("console", lambda m: erreurs.append(m.text) if m.type == "error" else None)
        page.on("pageerror", lambda e: erreurs.append(str(e)))
        page.add_init_script(path=str(ici / "faux_coeur.js"))
        page.goto(adresse); page.wait_for_timeout(2600)
        page.screenshot(path=str(sortie / f"principale-{largeur}.png"))
        deborde = page.evaluate("""() => [...document.querySelectorAll('body *')].filter(e => {
            const r = e.getBoundingClientRect(); return r.width && (r.right > innerWidth + 1 || r.left < -1); }).length""")
        verifier(deborde == 0, f"{largeur}x{hauteur} : rien ne dépasse de la fenêtre ({deborde})")
        coupes = page.evaluate("""() => [...document.querySelectorAll('.carte-valeur, .carte-titre, .chiffre, footer span, .rangee.tete div, .pastille')]
            .filter(e => e.scrollWidth > e.clientWidth + 1).map(e => e.textContent)""")
        verifier(not coupes, f"{largeur}x{hauteur} : aucun texte coupé {coupes}")
        verifier(not erreurs, f"{largeur}x{hauteur} : aucune erreur dans la page {erreurs[:3]}")
        # onglet Mémoire, aux trois tailles
        page.click("[data-module=memoire]"); page.wait_for_timeout(700)
        page.screenshot(path=str(sortie / f"memoire-{largeur}.png"))
        deborde = page.evaluate("""() => [...document.querySelectorAll('body *')].filter(e => {
            const r = e.getBoundingClientRect(); return r.width && (r.right > innerWidth + 1 || r.left < -1); }).length""")
        verifier(deborde == 0, f"{largeur}x{hauteur} : onglet Mémoire, rien ne dépasse de la fenêtre ({deborde})")
        coupes = page.evaluate("""() => [...document.querySelectorAll('#vue-memoire .carte-valeur, #vue-memoire .carte-titre, #vue-memoire .chiffre, footer span, #vue-memoire .rangee.tete div, #vue-memoire .pastille, .modules button')]
            .filter(e => e.scrollWidth > e.clientWidth + 1).map(e => e.textContent)""")
        verifier(not coupes, f"{largeur}x{hauteur} : onglet Mémoire, aucun texte coupé {coupes}")
        hors = page.evaluate("""() => [...document.querySelectorAll('#vue-memoire .carte')].filter(c => {
            const cadre = c.getBoundingClientRect();
            return [...c.querySelectorAll('span')].some(e => { const r = e.getBoundingClientRect(); return r.height && r.bottom > cadre.bottom - 4; }); }).length""")
        verifier(hors == 0, f"{largeur}x{hauteur} : onglet Mémoire, le contenu des cartes tient dans leur cadre ({hors})")
        verifier(not erreurs, f"{largeur}x{hauteur} : onglet Mémoire, aucune erreur dans la page {erreurs[:3]}")
        page.click("[data-module=reseau]"); page.wait_for_timeout(200)
        if largeur != 1152: page.close(); continue

        verifier(page.locator("#lignes .rangee").count() == 12, "12 lignes affichées")
        verifier(page.locator("#lignes b").count() == 0, "un nom contenant une balise reste du texte")
        verifier(page.locator("#lignes canvas").count() == 1, "l'icône fournie par le cœur est dessinée")
        verifier(page.locator("#regles").inner_text() == "1 règle active", "carte des limites")
        ligne = page.locator("#lignes .rangee:has-text('discord.exe')")
        verifier(ligne.locator(".petit:visible").count() == 1 and ligne.locator(".plus").is_visible(), "sans limite : seulement le bouton +")
        verifier(ligne.locator(".barre:visible").count() == 0, "sans trafic : pas de barre")
        ligne = page.locator("#lignes .rangee:has-text('lm studio.exe')")
        verifier(ligne.locator(".plus").is_hidden() and ligne.locator(".pastille").is_visible(), "avec limite : pastille et crayon, pas de +")
        verifier(ligne.locator(".barre:visible").count() == 2, "avec trafic : deux barres")
        boite = page.locator(".etiquettes span").first.bounding_box(); carte = page.locator(".carte").nth(3).bounding_box()
        verifier(boite["y"] + boite["height"] <= carte["y"] + carte["height"] - 8, "l'étiquette de limite tient dans sa carte")
        verifier("mis à jour le 18/12/2026 à" in page.locator("#version").inner_text(), "pied de page : version et date")
        # onglets et recherche
        page.click("[data-onglet=limites]"); verifier(page.locator("#lignes .rangee").count() == 2, "onglet Limités : 2 lignes")
        page.click("[data-onglet=actifs]"); verifier(page.locator("#lignes .rangee").count() == 7, "onglet Actifs : 7 lignes")
        page.click("[data-onglet=tous]"); page.fill("#recherche", "STUDIO")
        verifier(page.locator("#lignes .rangee").count() == 1, "recherche sans tenir compte des majuscules")
        page.fill("#recherche", "zzz"); verifier(page.locator("#vide").is_visible(), "message quand rien ne correspond")
        page.fill("#recherche", "")
        # curseur : double-clic, flèches, Entrée
        page.dblclick("#lignes .rangee:has-text('chrome.exe') .nom")
        verifier(page.locator("#curseur").evaluate("d => d.open"), "double-clic : le curseur s'ouvre")
        verifier(page.locator("#curseur-valeur").inner_text() == "10 Mo/s", "valeur de départ 10 Mo/s")
        for _ in range(5): page.keyboard.press("ArrowRight")
        verifier(page.locator("#curseur-valeur").inner_text() == "15 Mo/s", "flèches : 15 Mo/s")
        verifier(page.locator("#curseur-detail").inner_text() == "soit 120 Mbit/s", "équivalent en Mbit/s")
        page.screenshot(path=str(sortie / "curseur.png"))
        page.keyboard.press("Enter"); page.wait_for_timeout(300)
        appel = page.evaluate("window.__appels.filter(a => a[0] === 'limiter').pop()")
        verifier(appel == ["limiter", {"nom": "chrome.exe", "ko": 15000}], f"Entrée applique 15 000 Ko/s {appel}")
        verifier(page.locator("#lignes .rangee:has-text('chrome.exe') .pastille").inner_text() == "15 Mo/s", "la pastille apparaît")
        # Échap n'applique rien
        avant = page.evaluate("window.__appels.filter(a => a[0] === 'limiter').length")
        page.click("#lignes .rangee:has-text('chrome.exe') .petit:not(.plus)"); page.keyboard.press("ArrowRight"); page.keyboard.press("Escape")
        page.wait_for_timeout(200)
        verifier(page.evaluate("window.__appels.filter(a => a[0] === 'limiter').length") == avant, "Échap n'applique rien")
        # sans limite
        page.click("#lignes .rangee:has-text('chrome.exe') .pastille"); page.click("#curseur-retirer"); page.wait_for_timeout(300)
        verifier(page.locator("#lignes .rangee:has-text('chrome.exe') .plus").is_visible(), "« Sans limite » retire la limite")
        # interrupteur
        inter = page.locator("#lignes .rangee:has-text('steam.exe') .interrupteur")
        verifier(inter.get_attribute("aria-checked") == "false", "steam.exe : limite en pause")
        inter.click(); page.wait_for_timeout(300)
        verifier(inter.get_attribute("aria-checked") == "true", "interrupteur : limite remise en service")
        verifier(page.locator("#lignes .rangee:has-text('discord.exe') .interrupteur").is_disabled(), "interrupteur grisé sans limite")
        # réglages
        page.click("#ouvrir-reglages"); page.wait_for_timeout(200)
        page.screenshot(path=str(sortie / "reglages.png"))
        page.click("#pc-limite"); page.keyboard.press("Enter"); page.wait_for_timeout(300)
        verifier(page.locator("#pc-limite").inner_text() == "10 Mo/s", "limite du PC posée depuis les réglages")
        page.click("[data-unite=mbit]"); page.wait_for_timeout(300)
        verifier(page.locator("#pc-limite").inner_text() == "80 Mbit/s", "unité Mbit/s appliquée")
        page.click("#demarrage"); page.wait_for_timeout(300)
        verifier(page.locator("#demarrage").get_attribute("aria-checked") == "true", "lancement avec Windows demandé au cœur")
        page.click("#reglages [data-fermer]"); page.wait_for_timeout(1300)
        verifier("Mbit/s" in page.locator("#total-recu").inner_text(), "les débits passent en Mbit/s")
        page.screenshot(path=str(sortie / "principale-mbit.png"))
        # ---------- onglet Mémoire ----------
        mem = lambda nom: page.locator(f"#lignes-memoire .rangee:has-text('{nom}')")
        page.click("[data-module=memoire]"); page.wait_for_timeout(700)
        verifier(page.locator("#vue-reseau").is_hidden() and page.locator("#vue-memoire").is_visible(), "onglet Mémoire : l'écran change")
        verifier(page.locator("#sous-titre").inner_text() == "Mémoire en direct · RAM et VRAM", "sous-titre du module")
        verifier(page.locator("#lignes-memoire .rangee").count() == 12, "Mémoire : 12 lignes")
        verifier(page.locator("#lignes-memoire b").count() == 0, "Mémoire : un nom contenant une balise reste du texte")
        verifier(page.locator("#mem-ram").inner_text() == "18,5 Go" and page.locator("#mem-ram-note").inner_text() == "sur 32 Go · 58 %", "carte RAM")
        verifier(page.locator("#mem-vram").inner_text() == "9,6 Go" and page.locator("#mem-vram-note").inner_text() == "sur 12 Go · 80 %", "carte VRAM")
        verifier(page.locator("#mem-ecart").inner_text() == "410 Mo", "carte de la mémoire sans propriétaire")
        verifier(page.locator("#mem-etiquettes").inner_text().split() == ["winhelper32.exe", "+1", "2", "seuils"], "étiquettes : un nom, le reste compté")
        verifier(page.locator("#mem-surveiller").inner_text() == "1 programme se cache", "carte « À surveiller »")
        verifier(mem("winhelper32.exe").locator(".pastille").inner_text() == "Se cache ? 2 fois", "programme signalé à la deuxième coïncidence")
        verifier("a-surveiller" in mem("winhelper32.exe").get_attribute("class"), "sa ligne est mise en évidence")
        verifier(mem("svchost.exe").locator(".plus").is_visible(), "une seule coïncidence : pas de signalement")
        verifier(mem("lm studio.exe").locator(".pastille").inner_text() == "12 Go", "seuil posé : pastille")
        verifier(mem("chrome.exe").locator(".pastille").inner_text() == "2 Go dépassé", "seuil dépassé : pastille")
        verifier(mem("spotify.exe").locator(".barre:visible").count() == 1, "sans VRAM : une seule barre")
        verifier(len(mem("lm studio.exe").locator(".trace polyline").get_attribute("points").split()) == 60, "courbe d'une heure : 60 points")
        boite = mem("wow.exe").locator(".trace polyline").evaluate("e => e.getBBox().x")
        verifier(boite > 70, f"programme lancé depuis peu : sa courbe occupe la fin ({boite})")
        verifier(page.locator("#astuce").inner_text() == "Goulot lui-même : 14 Mo de RAM · 0,2 % du processeur", "pied de page : consommation de Goulot")
        page.screenshot(path=str(sortie / "memoire.png"))
        # filtres, cartes, recherche
        page.click("[data-filtre=surveiller]"); verifier(page.locator("#lignes-memoire .rangee").count() == 2, "filtre À surveiller : 2 lignes")
        page.click("[data-filtre=gourmands]"); verifier(page.locator("#lignes-memoire .rangee").count() == 4, "filtre Gourmands : 4 lignes")
        page.click("[data-carte=vram]")
        verifier(page.locator("#lignes-memoire .rangee").count() == 5 and page.locator("[data-filtre=vram]").get_attribute("aria-pressed") == "true", "clic sur la carte VRAM : 5 lignes, filtre coché")
        verifier("lm studio.exe" in page.locator("#lignes-memoire .rangee").first.inner_text(), "filtre Carte graphique : le plus gros occupant en haut")
        page.click("[data-carte=vram]"); verifier(page.locator("#lignes-memoire .rangee").count() == 12, "second clic sur la carte : liste entière")
        page.click("#mem-carte-surveiller"); verifier(page.locator("#lignes-memoire .rangee").count() == 2, "clic sur la carte À surveiller : 2 lignes")
        page.click("[data-filtre=tous]"); page.fill("#recherche-memoire", "WOW")
        verifier(page.locator("#lignes-memoire .rangee").count() == 1, "Mémoire : recherche")
        page.fill("#recherche-memoire", "zzz"); verifier(page.locator("#vide-memoire").is_visible(), "Mémoire : message quand rien ne correspond")
        page.fill("#recherche-memoire", "")
        # seuil d'alerte
        mem("discord.exe").locator(".plus").click()
        verifier(page.locator("#curseur-libelle").inner_text() == "Alerte au-delà de", "curseur du seuil : libellé")
        verifier(page.locator("#curseur-valeur").inner_text() == "1 Go", "seuil proposé : une fois et demie la mémoire du moment")
        verifier(page.locator("#curseur-retirer").is_hidden(), "pas de bouton « Sans alerte » sans seuil")
        page.keyboard.press("ArrowRight"); page.keyboard.press("ArrowRight")
        verifier(page.locator("#curseur-valeur").inner_text() == "2 Go", "flèches : par demi-gigaoctet")
        page.screenshot(path=str(sortie / "seuil.png"))
        page.keyboard.press("Enter"); page.wait_for_timeout(300)
        appel = page.evaluate("window.__appels.filter(a => a[0] === 'seuil').pop()")
        verifier(appel == ["seuil", {"nom": "discord.exe", "mo": 2048}], f"Entrée pose le seuil {appel}")
        verifier(mem("discord.exe").locator(".pastille").inner_text() == "2 Go", "la pastille du seuil apparaît")
        mem("lm studio.exe").locator(".pastille").click()
        verifier(page.locator("#curseur-valeur").inner_text() == "12 Go", "seuil existant repris dans le curseur")
        page.click("#curseur-retirer"); page.wait_for_timeout(300)
        verifier(mem("lm studio.exe").locator(".plus").is_visible(), "« Sans alerte » retire le seuil")
        # le curseur des débits n'a pas gardé les réglages du seuil
        page.click("[data-module=reseau]"); page.dblclick("#lignes .rangee:has-text('spotify.exe') .nom")
        verifier(page.locator("#curseur-libelle").inner_text() == "Débit maximal de téléchargement" and page.locator("#curseur-barre").get_attribute("max") == "50", "le curseur des débits retrouve ses réglages")
        page.keyboard.press("Escape"); page.click("[data-module=memoire]"); page.wait_for_timeout(500)
        # détail d'un programme
        mem("wow.exe").locator(".nom button").click(); page.wait_for_timeout(300)
        verifier(page.locator("#detail").evaluate("d => d.open"), "clic sur une ligne : le détail s'ouvre")
        verifier(page.locator("#detail-titre").inner_text() == "wow.exe" and page.locator("#detail-ram").inner_text() == "4,8 Go", "détail : nom et RAM")
        verifier(page.locator("#detail-chemin").inner_text().endswith("\\Essai\\wow.exe"), "détail : emplacement")
        verifier(page.locator("#detail-lance").inner_text().startswith(("aujourd'hui à", "hier à")), "détail : heure de lancement")
        verifier(len(page.locator("#detail-trait-ram").get_attribute("points").split()) == 60, "détail : courbe sur une heure")
        verifier("forte hausse" in page.locator("#detail-milieu").inner_text() and page.locator("#detail-repere").get_attribute("hidden") is None, "détail : repère sur la plus forte hausse")
        page.screenshot(path=str(sortie / "detail.png"))
        page.click("[data-duree=jour]")
        verifier(len(page.locator("#detail-trait-ram").get_attribute("points").split()) == 8, "détail : 24 h")
        page.click("[data-duree=semaine]")
        verifier(page.locator("#detail-vide").is_visible(), "détail : message tant que l'historique manque")
        page.click("#detail-dossier"); page.wait_for_timeout(200)
        verifier(page.evaluate("window.__appels.filter(a => a[0] === 'ouvrir').pop()") == ["ouvrir", {"nom": "wow.exe"}], "« Ouvrir le dossier » ne transmet que le nom")
        page.click("#detail-seuil"); page.keyboard.press("Enter"); page.wait_for_timeout(600)
        verifier(page.locator("#detail-alerte").inner_text() == "7,5 Go de RAM", "seuil posé depuis le détail")
        deborde = page.evaluate("""() => { const d = document.querySelector('#detail').getBoundingClientRect();
            return [...document.querySelectorAll('#detail *')].filter(e => { const r = e.getBoundingClientRect(); return r.width && (r.right > d.right + 1 || r.bottom > d.bottom + 1); }).length }""")
        verifier(deborde == 0, f"détail : rien ne dépasse de sa fenêtre ({deborde})")
        page.click("#detail button.principal"); page.wait_for_timeout(200)
        mem("winhelper32.exe").locator(".pastille").click(); page.wait_for_timeout(300)
        verifier(page.locator("#detail-titre").inner_text() == "winhelper32.exe" and "2 fois" in page.locator("#detail-soupcon").inner_text(), "pastille « Se cache ? » : détail avec la raison")
        page.click("#detail [data-fermer]"); page.wait_for_timeout(200)
        mem("svchost.exe").locator(".nom button").click(); page.wait_for_timeout(300)
        verifier(page.locator("#detail-dossier").is_disabled(), "emplacement inconnu : bouton du dossier grisé")
        page.click("#detail [data-fermer]")
        # PC sans carte graphique mesurable
        page.evaluate("window.__sansCarte = true"); page.wait_for_timeout(2400)
        verifier(page.locator("#mem-vram").inner_text() == "—" and page.locator("#mem-vram-note").inner_text() == "Non mesurée sur ce PC", "sans carte graphique : la carte VRAM le dit")
        page.evaluate("window.__sansCarte = false")
        page.click("[data-module=reseau]")
        verifier(page.locator("#vue-memoire").is_hidden() and page.locator("#astuce").inner_text().startswith("Double-clic"), "retour à l'onglet Réseau")
        # fenêtre et erreur du cœur
        page.click("[data-fenetre=masquer]")
        verifier(page.evaluate("window.__appels.pop()") == ["fenetre", {"action": "masquer"}], "bouton fermer : demande « masquer »")
        page.evaluate("window.__erreur = 'Le pilote réseau n’a pas pu démarrer.'"); page.wait_for_timeout(1300)
        verifier(page.locator("#alerte").is_visible(), "une erreur du pilote s'affiche")
        verifier(not erreurs, f"aucune erreur dans la page après les manipulations {erreurs[:3]}")
        page.close()
    # « goulot.exe --memoire » ouvre directement l'onglet Mémoire
    page = nav.new_page(viewport={"width": 1152, "height": 724})
    page.add_init_script(path=str(ici / "faux_coeur.js"))
    page.goto(adresse + "#memoire"); page.wait_for_timeout(900)
    verifier(page.locator("#vue-memoire").is_visible() and page.locator("#lignes-memoire .rangee").count() == 12, "ouverture directe sur l'onglet Mémoire")
    page.close()
    nav.close()
print("\n%d échec(s)" % len(echecs)); sys.exit(1 if echecs else 0)
