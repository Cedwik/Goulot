//! Codage base64, pour passer les icônes des programmes à l'interface.

const LETTRES: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn coder(octets: &[u8]) -> String {
    let mut sortie = String::with_capacity(octets.len().div_ceil(3) * 4);
    for bloc in octets.chunks(3) {
        let n = (bloc[0] as u32) << 16
            | (*bloc.get(1).unwrap_or(&0) as u32) << 8
            | *bloc.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= bloc.len() {
                sortie.push(LETTRES[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                sortie.push('=');
            }
        }
    }
    sortie
}

#[cfg(test)]
mod tests {
    use super::coder;

    #[test]
    fn exemples_de_la_norme() {
        // RFC 4648, section 10
        for (clair, attendu) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(coder(clair.as_bytes()), attendu);
        }
        assert_eq!(coder(&[0xff, 0xfe, 0xfd, 0x00]), "//79AA==");
    }
}
