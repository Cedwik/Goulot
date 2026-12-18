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
        # fenêtre et erreur du cœur
        page.click("[data-fenetre=masquer]")
        verifier(page.evaluate("window.__appels.pop()") == ["fenetre", {"action": "masquer"}], "bouton fermer : demande « masquer »")
        page.evaluate("window.__erreur = 'Le pilote réseau n’a pas pu démarrer.'"); page.wait_for_timeout(1300)
        verifier(page.locator("#alerte").is_visible(), "une erreur du pilote s'affiche")
        verifier(not erreurs, f"aucune erreur dans la page après les manipulations {erreurs[:3]}")
        page.close()
    nav.close()
print("\n%d échec(s)" % len(echecs)); sys.exit(1 if echecs else 0)
