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
        let minuscules = commande.to_lowercase();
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
    let interpreteur = ["\\cmd.exe", "\\powershell.exe", "\\pwsh.exe", "\\wscript.exe", "\\cscript.exe", "\\mshta.exe", "\\rundll32.exe"].iter().any(|i| nom.ends_with(i));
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

/// Parmi `dossiers` (chemins complets), ceux qu'aucun programme installé ne
/// revendique : ni par un chemin (`chemins` : emplacements, désinstallateurs,
/// icônes), ni par son nom ou son éditeur (`noms`).
/// C'est une présomption : un programme sans installateur y figure aussi.
pub fn orphelins(dossiers: &[String], chemins: &[String], noms: &[String]) -> Vec<String> {
    let chemins: Vec<String> = chemins.iter().map(|c| normaliser(c)).filter(|c| c.len() > 3).collect();
    let noms: Vec<String> = noms.iter().map(|n| n.trim().to_lowercase()).filter(|n| n.chars().count() >= 3).collect();
    let dedans = |interieur: &str, dossier: &str| interieur == dossier || interieur.strip_prefix(dossier).is_some_and(|r| r.starts_with('\\'));
    dossiers
        .iter()
        .filter(|dossier| {
            let d = normaliser(dossier);
            let nom = d.rsplit('\\').next().unwrap_or("");
            let systeme = JAMAIS.iter().any(|j| nom == *j || nom.starts_with(&format!("{j} "))) || nom.starts_with("windows") || nom.starts_with("microsoft");
            let par_chemin = chemins.iter().any(|c| dedans(c, &d) || dedans(&d, c));
            // « Razer » est revendiqué par « Razer Synapse », et inversement.
            let par_nom = nom.chars().count() >= 3 && noms.iter().any(|n| n.contains(nom) || nom.contains(n.as_str()));
            !(systeme || par_chemin || par_nom)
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
        for fausse in ["", "2026031", "202603145", "20261314", "20260332", "2026-03-14", "18990101", "abcdefgh"] {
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
        ] {
            assert_eq!(decouper_commande(refusee), None, "{refusee}");
        }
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
