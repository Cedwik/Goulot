//! Lecture minimale d'un paquet IP entrant : protocole et port local.
//! Les paquets viennent du réseau : chaque longueur est vérifiée avant lecture.

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Proto {
    Tcp,
    Udp,
}

/// Protocole, port de départ et port d'arrivée d'un paquet IP.
/// `None` : paquet illisible, autre protocole, ou fragment sans en-tête de transport.
pub fn extremites(p: &[u8]) -> Option<(Proto, u16, u16)> {
    match p.first()? >> 4 {
        4 => v4(p),
        6 => v6(p),
        _ => None,
    }
}

/// Pour un paquet entrant, le port de destination est le port local,
/// celui qui appartient à un programme du PC.
pub fn destination(p: &[u8]) -> Option<(Proto, u16)> {
    extremites(p).map(|(proto, _, arrivee)| (proto, arrivee))
}

fn proto(n: u8) -> Option<Proto> {
    match n {
        6 => Some(Proto::Tcp),
        17 => Some(Proto::Udp),
        _ => None,
    }
}

fn ports(p: &[u8], debut: usize) -> Option<(u16, u16)> {
    let o = p.get(debut..debut + 4)?;
    Some((u16::from_be_bytes([o[0], o[1]]), u16::from_be_bytes([o[2], o[3]])))
}

fn v4(p: &[u8]) -> Option<(Proto, u16, u16)> {
    if p.len() < 20 {
        return None;
    }
    let entete = ((p[0] & 0x0f) as usize) * 4;
    if entete < 20 {
        return None;
    }
    // Fragment qui n'est pas le premier : pas d'en-tête TCP/UDP dedans.
    if u16::from_be_bytes([p[6], p[7]]) & 0x1fff != 0 {
        return None;
    }
    let pr = proto(p[9])?;
    let (depart, arrivee) = ports(p, entete)?;
    Some((pr, depart, arrivee))
}

fn v6(p: &[u8]) -> Option<(Proto, u16, u16)> {
    if p.len() < 40 {
        return None;
    }
    let mut suivant = p[6];
    let mut pos = 40usize;
    // Au plus 8 en-têtes d'extension : au-delà, on laisse passer sans limiter.
    for _ in 0..8 {
        match suivant {
            6 | 17 => {
                let (depart, arrivee) = ports(p, pos)?;
                return Some((proto(suivant)?, depart, arrivee));
            }
            0 | 43 | 60 => {
                let e = p.get(pos..pos + 2)?;
                suivant = e[0];
                pos += (e[1] as usize + 1) * 8;
            }
            44 => {
                let e = p.get(pos..pos + 8)?;
                if u16::from_be_bytes([e[2], e[3]]) >> 3 != 0 {
                    return None;
                }
                suivant = e[0];
                pos += 8;
            }
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ipv4(proto: u8, port: u16, frag: u16) -> Vec<u8> {
        let mut p = vec![0u8; 20];
        p[0] = 0x45;
        p[6..8].copy_from_slice(&frag.to_be_bytes());
        p[9] = proto;
        p.extend_from_slice(&[0x01, 0xbb]);
        p.extend_from_slice(&port.to_be_bytes());
        p.extend_from_slice(&[0; 16]);
        p
    }

    fn ipv6(suivant: u8, reste: &[u8]) -> Vec<u8> {
        let mut p = vec![0u8; 40];
        p[0] = 0x60;
        p[6] = suivant;
        p.extend_from_slice(reste);
        p
    }

    #[test]
    fn ipv4_tcp_et_udp() {
        assert_eq!(destination(&ipv4(6, 50123, 0)), Some((Proto::Tcp, 50123)));
        assert_eq!(destination(&ipv4(17, 443, 0)), Some((Proto::Udp, 443)));
    }

    #[test]
    fn deux_extremites() {
        // Les paquets d'essai partent du port 443 (0x01bb).
        assert_eq!(extremites(&ipv4(6, 50123, 0)), Some((Proto::Tcp, 443, 50123)));
        let tcp = [0x01, 0xbb, 0xc3, 0x50, 0, 0, 0, 0];
        assert_eq!(extremites(&ipv6(17, &tcp)), Some((Proto::Udp, 443, 50000)));
    }

    #[test]
    fn ipv4_options() {
        let mut p = ipv4(6, 1234, 0);
        p[0] = 0x46; // en-tête de 24 octets
        p.splice(20..20, [0u8; 4]);
        assert_eq!(destination(&p), Some((Proto::Tcp, 1234)));
    }

    #[test]
    fn ipv4_refuses() {
        assert_eq!(destination(&ipv4(1, 80, 0)), None); // ICMP
        assert_eq!(destination(&ipv4(6, 80, 185)), None); // fragment suivant
        assert_eq!(destination(&ipv4(6, 80, 0x2000)), Some((Proto::Tcp, 80))); // premier fragment
        assert_eq!(destination(&[]), None);
        assert_eq!(destination(&[0x45; 19]), None);
        assert_eq!(destination(&ipv4(6, 80, 0)[..22]), None); // coupé avant le port
        let mut p = ipv4(6, 80, 0);
        p[0] = 0x44; // longueur d'en-tête impossible
        assert_eq!(destination(&p), None);
        p[0] = 0x4f; // en-tête annoncé plus long que le paquet
        assert_eq!(destination(&p), None);
    }

    #[test]
    fn ipv6_simple_et_extensions() {
        let tcp = [0, 80, 0xc3, 0x50, 0, 0, 0, 0];
        assert_eq!(destination(&ipv6(6, &tcp)), Some((Proto::Tcp, 50000)));
        // en-tête « saut par saut » de 8 octets, puis UDP
        let mut r = vec![17, 0, 0, 0, 0, 0, 0, 0];
        r.extend_from_slice(&tcp);
        assert_eq!(destination(&ipv6(0, &r)), Some((Proto::Udp, 50000)));
        // fragment : le premier est lu, les suivants non
        let mut f = vec![6, 0, 0, 0, 0, 0, 0, 0];
        f.extend_from_slice(&tcp);
        assert_eq!(destination(&ipv6(44, &f)), Some((Proto::Tcp, 50000)));
        f[2] = 0x01;
        assert_eq!(destination(&ipv6(44, &f)), None);
    }

    #[test]
    fn ipv6_refuses() {
        assert_eq!(destination(&ipv6(58, &[0; 8])), None); // ICMPv6
        assert_eq!(destination(&ipv6(6, &[0, 80])), None); // coupé
        assert_eq!(destination(&ipv6(0, &[0, 255])), None); // extension qui déborde
        // chaîne d'extensions sans fin
        let mut r = Vec::new();
        for _ in 0..20 {
            r.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        }
        assert_eq!(destination(&ipv6(0, &r)), None);
    }

    #[test]
    fn octets_quelconques_sans_panique() {
        let mut x: u32 = 12345;
        for longueur in 0..120usize {
            for _ in 0..200 {
                let p: Vec<u8> = (0..longueur)
                    .map(|_| {
                        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                        (x >> 24) as u8
                    })
                    .collect();
                let _ = destination(&p);
            }
        }
    }
}
