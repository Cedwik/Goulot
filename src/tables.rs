//! Lecture des tables « port → programme » rendues par Windows
//! (GetExtendedTcpTable / GetExtendedUdpTable) : un compteur sur 4 octets,
//! puis des lignes de taille fixe.

/// Lignes de la table : (taille d'une ligne, place du port local, place du n° de processus).
pub const TCP4: (usize, usize, usize) = (24, 8, 20);
pub const TCP6: (usize, usize, usize) = (56, 20, 52);
pub const UDP4: (usize, usize, usize) = (12, 4, 8);
pub const UDP6: (usize, usize, usize) = (28, 20, 24);

/// Appelle `sortie(port, processus)` pour chaque ligne réellement présente dans le tampon.
pub fn lire(tampon: &[u8], forme: (usize, usize, usize), mut sortie: impl FnMut(u16, u32)) {
    let (ligne, place_port, place_pid) = forme;
    let Some(compte) = tampon.get(..4) else { return };
    let annonce = u32::from_le_bytes([compte[0], compte[1], compte[2], compte[3]]) as usize;
    let presentes = (tampon.len() - 4) / ligne;
    for i in 0..annonce.min(presentes) {
        let l = &tampon[4 + i * ligne..4 + (i + 1) * ligne];
        // Le port est rangé dans l'ordre du réseau (octet fort d'abord).
        let port = u16::from_be_bytes([l[place_port], l[place_port + 1]]);
        let pid = u32::from_le_bytes([
            l[place_pid],
            l[place_pid + 1],
            l[place_pid + 2],
            l[place_pid + 3],
        ]);
        sortie(port, pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(forme: (usize, usize, usize), lignes: &[(u16, u32)], annonce: u32) -> Vec<u8> {
        let mut t = annonce.to_le_bytes().to_vec();
        for (port, pid) in lignes {
            let mut l = vec![0xAAu8; forme.0];
            l[forme.1..forme.1 + 4].copy_from_slice(&[(port >> 8) as u8, *port as u8, 0, 0]);
            l[forme.2..forme.2 + 4].copy_from_slice(&pid.to_le_bytes());
            t.extend_from_slice(&l);
        }
        t
    }

    #[test]
    fn quatre_formes() {
        for forme in [TCP4, TCP6, UDP4, UDP6] {
            let t = table(forme, &[(443, 1000), (50123, 77)], 2);
            let mut vu = Vec::new();
            lire(&t, forme, |p, i| vu.push((p, i)));
            assert_eq!(vu, vec![(443, 1000), (50123, 77)]);
        }
    }

    #[test]
    fn compteur_menteur_ou_tampon_court() {
        let t = table(TCP4, &[(80, 1)], 5000);
        let mut n = 0;
        lire(&t, TCP4, |_, _| n += 1);
        assert_eq!(n, 1);
        lire(&[1, 0], TCP4, |_, _| n += 1);
        lire(&[], TCP4, |_, _| n += 1);
        lire(&t[..20], TCP4, |_, _| n += 1);
        assert_eq!(n, 1);
    }
}
