//! Les programmes installés : ce que Windows en dit dans sa liste, comment les
//! désinstaller, et les dossiers que plus aucun programme ne revendique.
//!
//! Tout ici est du calcul : la lecture de la liste de Windows et le lancement
//! d'un désinstallateur sont faits par la fenêtre.

use crate::disque::normaliser;

/// Un programme de la liste de Windows (« Applications installées »).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Programme {
    /// Nom de sa clé dans la liste de Windows : sert à le désigner.
    pub cle: String,
    pub nom: String,
    pub editeur: String,
    /// Taille annoncée par son installateur, en Ko.
    pub taille_ko: Option<u64>,
    /// Date d'installation, telle que Windows la note : `AAAAMMJJ`.
    pub date: Option<String>,
    pub emplacement: Option<String>,
    /// Commande de désinstallation inscrite par le programme.
    pub commande: Option<String>,
    /// Installé par Windows Installer : désinstallé par son identifiant.
    pub msi: bool,
}

/// `20260314` → `14/03/2026`. Toute autre forme est ignorée.
pub fn date_lisible(date: &str) -> Option<String> {
    if date.len() != 8 || !date.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (annee, mois, jour) = (&date[..4], &date[4..6], &date[6..]);
    let valide = (1..=12).contains(&mois.parse::<u32>().ok()?) && (1..=31).contains(&jour.parse::<u32>().ok()?) && annee >= "1990";
    valide.then(|| format!("{jour}/{mois}/{annee}"))
}

/// Un chemin complet sur un lecteur : `C:\…`. Ni relatif, ni réseau.
pub fn chemin_complet(chemin: &str) -> bool {
    let c = chemin.as_bytes();
    c.len() > 3 && c[0].is_ascii_alphabetic() && c[1] == b':' && (c[2] == b'\\' || c[2] == b'/') && !chemin.contains('"')
}

/// Programmes de Windows qui en lancent d'autres : jamais pris pour un désinstallateur.
const INTERPRETEURS: [&str; 14] = [
    "\\cmd.exe", "\\powershell.exe", "\\powershell_ise.exe", "\\pwsh.exe", "\\wscript.exe", "\\cscript.exe", "\\mshta.exe", "\\rundll32.exe",
    "\\regsvr32.exe", "\\conhost.exe", "\\forfiles.exe", "\\wsl.exe", "\\bash.exe", "\\msiexec.exe",
];

/// Sépare une commande de désinstallation en programme et arguments.
/// Refuse ce qui ne désigne pas un `.exe` par son chemin complet : Goulot ne
/// lance ni commande relative, ni interpréteur de commandes.
pub fn decouper_commande(commande: &str) -> Option<(String, String)> {
    let commande = commande.trim();
    let (programme, arguments) = if let Some(reste) = commande.strip_prefix('"') {
        let fin = reste.find('"')?;
        (&reste[..fin], reste[fin + 1..].trim())
    } else {
        // Sans guillemets : le programme va jusqu'au premier « .exe » suivi d'une espace ou de la fin.
        // Minuscules ASCII seulement : les longueurs restent celles de la commande d'origine.
        let minuscules = commande.to_ascii_lowercase();
        let mut depart = 0;
        loop {
            let fin = depart + minuscules.get(depart..)?.find(".exe")? + 4;
            if minuscules[fin..].starts_with(' ') || fin == minuscules.len() {
                break (&commande[..fin], commande[fin..].trim());
            }
            depart = fin;
        }
    };
    let nom = normaliser(programme);
    // Ni détour (`..`), ni nom court (`POWERS~1.EXE`), ni caractère de commande.
    let detourne = nom.split('\\').any(|m| m == ".." || m == ".") || nom.contains('~') || programme.chars().any(char::is_control);
    if detourne {
        return None;
    }
    let interpreteur = INTERPRETEURS.iter().any(|i| nom.ends_with(i));
    (chemin_complet(programme) && nom.ends_with(".exe") && !interpreteur).then(|| (programme.to_string(), arguments.to_string()))
}

/// L'identifiant Windows Installer d'un programme, si sa clé en est un :
/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
pub fn identifiant_msi(cle: &str) -> Option<&str> {
    let interieur = cle.strip_prefix('{')?.strip_suffix('}')?;
    let forme = interieur.len() == 36
        && interieur.bytes().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == b'-' } else { c.is_ascii_hexdigit() });
    forme.then_some(cle)
}

/// Dossiers que Windows ou des pilotes posent eux-mêmes : jamais proposés.
const JAMAIS: [&str; 22] = [
    "common files", "internet explorer", "msbuild", "reference assemblies", "dotnet", "uninstall information", "modifiablewindowsapps",
    "windowsapps", "windowspowershell", "package cache", "installshield installation information", "nvidia corporation", "nvidia",
    "intel", "amd", "realtek", "microsoft", "windows", "google", "mozilla maintenance service", "programs", "temp",
];

/// La description d'une tâche planifiée (sortie de `schtasks /Query /XML`)
/// désigne-t-elle bien ce `programme` ? Sert à repérer une tâche restée sur
/// l'ancien dossier après un déplacement de Goulot. La comparaison ne retient que
/// les lettres et chiffres sans accent : elle ne dépend ainsi ni de l'encodage de
/// la sortie (16 bits ou page de codes), ni des guillemets, ni des `&amp;`.
pub fn tache_vise(description: &[u8], programme: &str) -> bool {
    let retenus = |octets: &mut dyn Iterator<Item = u8>| -> Vec<u8> { octets.filter(u8::is_ascii_alphanumeric).map(|o| o.to_ascii_lowercase()).collect() };
    // « amp » vient de l'écriture XML de « & ».
    let texte = retenus(&mut description.iter().copied());
    let cherche = retenus(&mut programme.replace('&', "amp").bytes());
    // `<Command>C:\…\goulot.exe` devient « commandc…goulotexe » une fois les signes retirés.
    // Ce qui suit n'est pas regardé : selon les cas, Windows y range aussi les arguments.
    let attendu = [b"command".as_slice(), &cherche].concat();
    !cherche.is_empty() && texte.windows(attendu.len()).any(|fenetre| fenetre == attendu)
}

/// Remplace les variables de Windows (`%ProgramFiles%\\App`) par leur valeur.
/// `variables` : noms sans les `%`, et valeurs. La casse du nom ne compte pas.
pub fn developper(chemin: &str, variables: &[(String, String)]) -> String {
    let mut resultat = chemin.to_string();
    for (nom, valeur) in variables {
        let cherche = format!("%{}%", nom.to_ascii_lowercase());
        // Minuscules ASCII : les positions restent celles du texte d'origine.
        while let Some(debut) = resultat.to_ascii_lowercase().find(&cherche) {
            // Une valeur qui contient sa propre variable tournerait sans fin.
            if valeur.to_ascii_lowercase().contains(&cherche) {
                break;
            }
            resultat.replace_range(debut..debut + cherche.len(), valeur);
        }
    }
    resultat
}

/// Lettres et chiffres seulement, en minuscules : « Node.js » et « nodejs » se valent.
fn essentiel(nom: &str) -> String {
    nom.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Initiales des mots : « Windows Subsystem for Linux » → « wsfl » et « wsl ».
fn initiales(nom: &str) -> [String; 2] {
    let mots: Vec<&str> = nom.split(|c: char| !c.is_alphanumeric()).filter(|m| !m.is_empty()).collect();
    let premiere = |m: &&str| m.chars().next().into_iter().flat_map(char::to_lowercase);
    let toutes: String = mots.iter().flat_map(premiere).collect();
    // Sans les petits mots de liaison, que les sigles sautent.
    let grandes: String = mots.iter().filter(|m| m.chars().count() > 3 || m.chars().next().is_some_and(char::is_uppercase)).flat_map(premiere).collect();
    [toutes, grandes]
}

/// Parmi `dossiers` (chemins complets), ceux qu'aucun programme installé ne
/// revendique : ni par un chemin (`chemins` : emplacements, désinstallateurs,
/// icônes), ni par son nom ou son éditeur (`noms`).
/// C'est une présomption : un programme sans installateur y figure aussi. Dans
/// le doute, un dossier n'est pas proposé : mieux vaut un reste oublié qu'un
/// programme vivant montré du doigt.
pub fn orphelins(dossiers: &[String], chemins: &[String], noms: &[String]) -> Vec<String> {
    let chemins: Vec<String> = chemins.iter().map(|c| normaliser(c.trim().trim_matches('"'))).filter(|c| c.len() > 3).collect();
    let essentiels: Vec<String> = noms.iter().map(|n| essentiel(n)).filter(|n| n.chars().count() >= 3).collect();
    let mots = |texte: &str| -> Vec<String> { texte.split(|c: char| !c.is_alphanumeric()).filter(|m| !m.is_empty()).map(str::to_lowercase).collect() };
    let mots_des_noms: Vec<String> = noms.iter().flat_map(|n| mots(n)).collect();
    let sigles: Vec<String> = noms.iter().flat_map(|n| initiales(n)).filter(|s| s.chars().count() >= 3).collect();
    let dedans = |interieur: &str, dossier: &str| interieur == dossier || interieur.strip_prefix(dossier).is_some_and(|r| r.starts_with('\\'));
    dossiers
        .iter()
        .filter(|dossier| {
            let d = normaliser(dossier);
            let nom = d.rsplit('\\').next().unwrap_or("");
            let court = essentiel(nom);
            // Un nom trop court (« Go », « R ») ne se rapproche de rien avec certitude : jamais proposé.
            if court.chars().count() < 3 {
                return false;
            }
            let systeme = JAMAIS.iter().any(|j| nom == *j || nom.starts_with(&format!("{j} "))) || nom.starts_with("windows") || nom.starts_with("microsoft");
            let par_chemin = chemins.iter().any(|c| dedans(c, &d) || dedans(&d, c));
            // « Razer » est revendiqué par « Razer Synapse », et inversement ; « nodejs » par « Node.js ».
            let par_nom = essentiels.iter().any(|n| n.contains(&court) || court.contains(n.as_str()));
            let par_sigle = sigles.contains(&court);
            // « OpenSSL-Win64 » est revendiqué par « OpenSSL 3.2 (64-bit) » : même premier mot.
            let par_mot = mots(nom).first().is_some_and(|premier| premier.chars().count() >= 4 && mots_des_noms.contains(premier));
            !(systeme || par_chemin || par_nom || par_sigle || par_mot)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_date_de_windows_devient_lisible() {
        assert_eq!(date_lisible("20260314").as_deref(), Some("14/03/2026"));
        for fausse in ["", "2026031", "202603145", "20261314", "20260332", "20260300", "20260014", "2026-03-14", "18990101", "abcdefgh"] {
            assert_eq!(date_lisible(fausse), None, "{fausse}");
        }
    }

    #[test]
    fn une_commande_se_separe_en_programme_et_arguments() {
        let d = |c: &str| decouper_commande(c);
        assert_eq!(d(r#""C:\Program Files\Jeu\unins000.exe" /SILENT"#), Some((r"C:\Program Files\Jeu\unins000.exe".into(), "/SILENT".into())));
        assert_eq!(d(r"C:\Program Files\Mon Jeu\Uninstall.exe"), Some((r"C:\Program Files\Mon Jeu\Uninstall.exe".into(), String::new())));
        assert_eq!(d(r"C:\Outils\app.exe.old\vrai.EXE --uninstall --force"), Some((r"C:\Outils\app.exe.old\vrai.EXE".into(), "--uninstall --force".into())));
        assert_eq!(d(r#"  "D:\Jeux\Epic\uninst.exe"  "#), Some((r"D:\Jeux\Epic\uninst.exe".into(), String::new())));
    }

    #[test]
    fn une_commande_douteuse_est_refusee() {
        for refusee in [
            "",
            "unins000.exe /SILENT",
            r"..\..\Windows\System32\format.exe C:",
            r"\\serveur\partage\unins.exe",
            r#""C:\Windows\System32\cmd.exe" /c del /s /q C:\"#,
            r"C:\Windows\System32\rundll32.exe dfshim.dll,ShArpMaintain app",
            r#"powershell.exe -Command "Remove-Item C:\ -Recurse""#,
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe -File x.ps1",
            r#""C:\Program Files\Jeu\unins000.exe"#,
            r"C:\Program Files\Jeu\desinstaller.bat",
            r"C:\Program Files\Jeu\outil.exefaux",
            r#""C:\Windows\System32\mshta.exe" x.hta"#,
            r"C:\Program Files\PowerShell\7\pwsh.exe -c x",
            r"C:\Windows\System32\wscript.exe x.vbs",
            r"C:\Windows\System32\cscript.exe x.vbs",
            r"C:\Windows\System32\conhost.exe cmd.exe /c x",
            r"C:\Windows\System32\forfiles.exe /c calc.exe",
            r"C:\Windows\System32\wsl.exe rm -rf /mnt/c",
            r"C:\Windows\System32\regsvr32.exe /s /u scrobj.dll",
            r"C:\Windows\System32\msiexec.exe /i http://exemple/x.msi",
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell_ise.exe",
            r"C:\Windows\System32\WindowsPowerShell\v1.0\POWERS~1.EXE -c x",
            r"C:\Jeux\..\Windows\x.exe",
            "C:\\Jeux\\a\tb.exe",
            r"C:relatif.exe",
            r#"C:\Jeux\a"b.exe"#,
        ] {
            assert_eq!(decouper_commande(refusee), None, "{refusee}");
        }
    }

    #[test]
    fn une_lettre_etrangere_ne_fait_pas_tomber_la_decoupe() {
        // « İ » change de longueur en passant en minuscules : la découpe ne doit pas s'y perdre.
        assert_eq!(
            decouper_commande("C:\\Program Files\\\u{130}stanbul\\unins000.EXE /S"),
            Some(("C:\\Program Files\\\u{130}stanbul\\unins000.EXE".into(), "/S".into()))
        );
        assert_eq!(decouper_commande("C:\\\u{23a}\\a.exe"), Some(("C:\\\u{23a}\\a.exe".into(), String::new())));
        assert_eq!(decouper_commande("\u{130}\u{130}\u{130}.exe"), None);
    }

    #[test]
    fn une_tache_restee_sur_l_ancien_dossier_se_reconnait() {
        let xml = |commande: &str| format!("<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n<Task><Actions Context=\"Author\"><Exec><Command>{commande}</Command><Arguments>--moteur</Arguments></Exec></Actions></Task>");
        let ici = r"C:\Program Files\Goulot\goulot.exe";
        assert!(tache_vise(xml(r#""C:\Program Files\Goulot\goulot.exe""#).as_bytes(), ici));
        assert!(tache_vise(xml(r"c:\program files\goulot\GOULOT.EXE").as_bytes(), ici));
        assert!(tache_vise(xml(r#""C:\Program Files\Goulot\goulot.exe" --moteur"#).as_bytes(), ici));
        // Sortie en 16 bits : les mêmes lettres, séparées par des zéros.
        let seize: Vec<u8> = xml(r#""C:\Program Files\Goulot\goulot.exe""#).encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(tache_vise(&seize, ici));
        // Un « & » du chemin est écrit « &amp; » dans la description.
        assert!(tache_vise(xml(r"D:\R&amp;D\Goulot\goulot.exe").as_bytes(), r"D:\R&D\Goulot\goulot.exe"));
        // L'ancien dossier, un dossier voisin, ou un chemin plus long : ce n'est pas celui-ci.
        for ailleurs in [r"C:\Users\Cedric\Downloads\Goulot\goulot.exe", r"C:\Program Files\Goulot2\goulot.exe", r"C:\Program Files\Goulot\autre.exe", r"X:\C\Program Files\Goulot\goulot.exe", ""] {
            assert!(!tache_vise(xml(ailleurs).as_bytes(), ici), "{ailleurs}");
        }
        assert!(!tache_vise(b"ERREUR : le fichier est introuvable", ici));
        assert!(!tache_vise(xml(ici).as_bytes(), ""));
    }

    #[test]
    fn les_variables_de_windows_sont_developpees() {
        let variables = vec![("ProgramFiles".to_string(), r"C:\Program Files".to_string()), ("Boucle".to_string(), "%boucle%x".to_string())];
        assert_eq!(developper(r"%PROGRAMFILES%\App\a.exe", &variables), r"C:\Program Files\App\a.exe");
        assert_eq!(developper(r"%programfiles%\%ProgramFiles%", &variables), r"C:\Program Files\C:\Program Files");
        assert_eq!(developper(r"%Inconnue%\App", &variables), r"%Inconnue%\App");
        assert_eq!(developper("%Boucle%", &variables), "%Boucle%");
    }

    #[test]
    fn un_programme_vivant_n_est_pas_pris_pour_un_reste() {
        let dossiers: Vec<String> =
            ["nodejs", "WSL", "obs-studio", "OpenSSL-Win64", "Go", "R", "Killer Networking", "PCHealthCheck", "App", "Autre", "VieuxJeu", "Microsoft Office", "Windows NT", "dotnet"]
                .iter()
                .map(|nom| format!(r"C:\Program Files\{nom}"))
                .collect();
        let noms: Vec<String> =
            ["Node.js", "Windows Subsystem for Linux", "OBS Studio", "OpenSSL 3.2 (64-bit)", "Killer Networking Software", "Windows PC Health Check"].iter().map(|s| s.to_string()).collect();
        // Un chemin entre guillemets revendique aussi son dossier.
        let chemins = vec![r#""C:\Program Files\App\app.exe""#.to_string()];
        assert_eq!(orphelins(&dossiers, &chemins, &noms), [r"C:\Program Files\Autre", r"C:\Program Files\VieuxJeu"]);
        // Un nom plus court que le dossier le revendique, et un nom de moins de trois lettres jamais.
        assert!(orphelins(&[r"C:\Program Files\Razer Synapse".to_string()], &[], &["Razer".to_string()]).is_empty());
        assert_eq!(orphelins(&[r"C:\Program Files\Razer Synapse".to_string()], &[], &["Ra".to_string()]).len(), 1);
    }

    #[test]
    fn l_identifiant_windows_installer_a_une_forme_stricte() {
        assert!(identifiant_msi("{AC76BA86-7AD7-1036-7B44-AC0F074E4100}").is_some());
        for faux in ["AC76BA86-7AD7-1036-7B44-AC0F074E4100", "{AC76BA86-7AD7-1036-7B44-AC0F074E410}", "{AC76BA86_7AD7-1036-7B44-AC0F074E4100}", "{ZC76BA86-7AD7-1036-7B44-AC0F074E4100}", "Steam App 123", "{} /x"] {
            assert!(identifiant_msi(faux).is_none(), "{faux}");
        }
    }

    #[test]
    fn un_dossier_revendique_n_est_pas_un_reste() {
        let dossiers: Vec<String> = [
            r"C:\Program Files\Razer",
            r"C:\Program Files\Steam",
            r"C:\Program Files\Common Files",
            r"C:\Program Files\Windows Defender",
            r"C:\Program Files\NVIDIA Corporation",
            r"C:\Program Files\Logi",
            r"C:\Program Files\VieuxJeu",
            r"C:\Program Files (x86)\Epic Games",
            r"C:\Program Files\Goulot",
            r"C:\Program Files\7-Zip",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let chemins = vec![r"C:\Program Files\Steam\uninstall.exe".to_string(), r"c:/program files/goulot/".to_string(), r"C:\Program Files (x86)\Epic Games\Launcher\Portal".to_string(), "C:\\".to_string()];
        let noms = vec!["Logitech G HUB".to_string(), "Logi".to_string(), "7-Zip 24.08 (x64)".to_string(), "x".to_string()];
        assert_eq!(orphelins(&dossiers, &chemins, &noms), [r"C:\Program Files\Razer", r"C:\Program Files\VieuxJeu"]);
        // Sans rien d'installé, les dossiers de Windows restent quand même à l'abri.
        let restes = orphelins(&dossiers, &[], &[]);
        assert!(!restes.iter().any(|r| r.contains("Common Files") || r.contains("Windows") || r.contains("NVIDIA")));
        assert_eq!(restes.len(), 7);
    }
}
