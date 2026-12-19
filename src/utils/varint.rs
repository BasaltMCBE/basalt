//! Entiers à taille variable (7 bits par octet, « LEB128 »), et leur version signée en
//! zigzag : le codage du protocole Bedrock, du NBT réseau, de LevelDB et des recettes.

/// Lit un entier variable non signé de 32 bits (5 octets au plus).
pub fn read_varu32(d: &[u8], pos: &mut usize) -> Option<u32> {
    let mut v = 0u32;
    for shift in (0..35).step_by(7) {
        let b = *d.get(*pos)?;
        *pos += 1;
        v |= ((b & 0x7f) as u32) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Lit un entier variable non signé de 64 bits (10 octets au plus).
pub fn read_varu64(d: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..70).step_by(7) {
        let b = *d.get(*pos)?;
        *pos += 1;
        v |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Lit un entier variable signé de 32 bits (zigzag).
pub fn read_vari32(d: &[u8], pos: &mut usize) -> Option<i32> {
    let v = read_varu32(d, pos)?;
    Some(((v >> 1) as i32) ^ -((v & 1) as i32))
}

/// Lit un entier variable signé de 64 bits (zigzag).
pub fn read_vari64(d: &[u8], pos: &mut usize) -> Option<i64> {
    let v = read_varu64(d, pos)?;
    Some(((v >> 1) as i64) ^ -((v & 1) as i64))
}

/// Écrit un entier variable non signé de 32 bits.
pub fn write_varu32(out: &mut Vec<u8>, v: u32) {
    write_varu64(out, v as u64);
}

/// Écrit un entier variable non signé de 64 bits.
pub fn write_varu64(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Écrit un entier variable signé de 32 bits (zigzag).
pub fn write_vari32(out: &mut Vec<u8>, v: i32) {
    write_varu32(out, ((v << 1) ^ (v >> 31)) as u32);
}

/// Écrit un entier variable signé de 64 bits (zigzag).
pub fn write_vari64(out: &mut Vec<u8>, v: i64) {
    write_varu64(out, ((v << 1) ^ (v >> 63)) as u64);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_limits() {
        for v in [
            0i64,
            1,
            -1,
            63,
            -64,
            300,
            i32::MAX as i64,
            i32::MIN as i64,
            i64::MAX,
            i64::MIN,
        ] {
            let mut out = Vec::new();
            write_vari64(&mut out, v);
            assert_eq!(read_vari64(&out, &mut 0), Some(v));
            if let Ok(v) = i32::try_from(v) {
                let mut out = Vec::new();
                write_vari32(&mut out, v);
                assert_eq!(read_vari32(&out, &mut 0), Some(v));
            }
        }
        let mut out = Vec::new();
        write_varu32(&mut out, 300);
        assert_eq!(out, [0xac, 0x02]);
        // Plus de 5 (ou 10) octets : refusé, comme avant
        assert_eq!(read_varu32(&[0x80; 6], &mut 0), None);
        assert_eq!(read_varu64(&[0x80; 11], &mut 0), None);
        // Tronqué : refusé
        assert_eq!(read_varu32(&[0x80], &mut 0), None);
    }
}
