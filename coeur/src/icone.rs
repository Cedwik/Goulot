//! Mise en forme des icônes des programmes pour l'interface.
//! Windows les dessine en bleu-vert-rouge avec la transparence déjà mêlée aux
//! couleurs ; l'interface attend du rouge-vert-bleu avec la transparence à part.

pub const COTE: usize = 32;

/// Transforme sur place une image dessinée par Windows sur un fond vide.
/// Rend `false` si elle est entièrement vide (rien à montrer).
pub fn vers_rvba(points: &mut [u8]) -> bool {
    let sans_transparence = points.chunks_exact(4).all(|p| p[3] == 0);
    let mut visible = false;
    for p in points.chunks_exact_mut(4) {
        let (bleu, vert, rouge, mut alpha) = (p[0], p[1], p[2], p[3]);
        if sans_transparence {
            // Vieille icône sans transparence : seul le fond, resté noir, est vide.
            alpha = if bleu | vert | rouge == 0 { 0 } else { 255 };
            p[..3].copy_from_slice(&[rouge, vert, bleu]);
        } else {
            let demeler = |c: u8| match alpha {
                0 => 0,
                a => ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8,
            };
            p[..3].copy_from_slice(&[demeler(rouge), demeler(vert), demeler(bleu)]);
        }
        p[3] = alpha;
        visible |= alpha != 0;
    }
    visible
}

#[cfg(test)]
mod tests {
    use super::vers_rvba;

    #[test]
    fn avec_transparence() {
        // opaque, à moitié transparent (couleurs déjà divisées par deux), vide
        let mut p = [10, 20, 30, 255, 50, 100, 127, 128, 0, 0, 0, 0];
        assert!(vers_rvba(&mut p));
        assert_eq!(p[..4], [30, 20, 10, 255]);
        assert_eq!(p[4..8], [253, 199, 100, 128]);
        assert_eq!(p[8..], [0, 0, 0, 0]);
    }

    #[test]
    fn sans_transparence() {
        let mut p = [10, 20, 30, 0, 0, 0, 0, 0];
        assert!(vers_rvba(&mut p));
        assert_eq!(p, [30, 20, 10, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn vide_ou_incoherente() {
        assert!(!vers_rvba(&mut [0u8; 64]));
        assert!(!vers_rvba(&mut []));
        // couleur plus forte que sa transparence : on plafonne, sans panique
        let mut p = [255, 255, 255, 1];
        assert!(vers_rvba(&mut p));
        assert_eq!(p, [255, 255, 255, 1]);
    }
}
