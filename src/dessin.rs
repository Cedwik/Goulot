//! Dessin de l'icône (32 × 32) : un carré arrondi de couleur, avec une flèche
//! vers le bas arrêtée par une barre. Orange quand une limite agit, gris sinon.

pub const COTE: usize = 32;
pub const ORANGE: u32 = 0xFFE8_7A1D;
pub const GRIS: u32 = 0xFF6B_7280;
const BLANC: u32 = 0xFFFF_FFFF;

/// Points de l'image, ligne par ligne depuis le haut, au format 0xAARRVVBB.
/// 0 = transparent.
pub fn icone(couleur: u32) -> Vec<u32> {
    let mut image = vec![0u32; COTE * COTE];
    for y in 0..COTE as i32 {
        for x in 0..COTE as i32 {
            let mut point = 0;
            if dans_carre_arrondi(x, y) {
                point = couleur;
                let tige = (14..18).contains(&x) && (5..16).contains(&y);
                let pointe = (15..=22).contains(&y) && (x - 15).abs().min((x - 16).abs()) <= 22 - y;
                let barre = (8..24).contains(&x) && (24..27).contains(&y);
                if tige || pointe || barre {
                    point = BLANC;
                }
            }
            image[y as usize * COTE + x as usize] = point;
        }
    }
    image
}

fn dans_carre_arrondi(x: i32, y: i32) -> bool {
    const RAYON: i32 = 7;
    let max = COTE as i32 - 1;
    let dx = (RAYON - x).max(x - (max - RAYON)).max(0);
    let dy = (RAYON - y).max(y - (max - RAYON)).max(0);
    dx * dx + dy * dy <= RAYON * RAYON
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forme_generale() {
        let i = icone(ORANGE);
        assert_eq!(i.len(), 1024);
        assert_eq!(i[0], 0, "coin transparent");
        assert_eq!(i[COTE * COTE - 1], 0);
        assert_eq!(i[2 * COTE + 16], ORANGE, "bord haut coloré");
        assert_eq!(i[10 * COTE + 16], BLANC, "tige");
        assert_eq!(i[25 * COTE + 16], BLANC, "barre");
        assert_eq!(i[23 * COTE + 16], ORANGE, "espace entre flèche et barre");
        // symétrie gauche-droite
        for y in 0..COTE {
            for x in 0..COTE {
                assert_eq!(i[y * COTE + x], i[y * COTE + (COTE - 1 - x)]);
            }
        }
        // tout point est soit transparent, soit opaque
        assert!(i.iter().all(|p| *p == 0 || *p >> 24 == 0xFF));
    }
}
