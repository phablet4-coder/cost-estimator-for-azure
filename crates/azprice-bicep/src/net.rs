//! IPv4 CIDR blocks: parse, contain, overlap, and allocate the next free aligned block.

use std::fmt;
use std::net::Ipv4Addr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    pub addr: u32,
    pub len: u8,
}

impl Cidr {
    /// Parses `a.b.c.d/n`. Host bits must be zero (`10.0.0.5/16` is rejected), as Azure requires.
    pub fn parse(s: &str) -> Option<Cidr> {
        let (a, l) = s.trim().split_once('/')?;
        let len: u8 = l.trim().parse().ok()?;
        if len > 32 {
            return None;
        }
        let ip: Ipv4Addr = a.trim().parse().ok()?;
        let c = Cidr { addr: u32::from(ip), len };
        (c.addr & !c.mask() == 0).then_some(c)
    }

    pub fn mask(&self) -> u32 {
        if self.len == 0 {
            0
        } else {
            u32::MAX << (32 - self.len)
        }
    }

    pub fn last(&self) -> u32 {
        self.addr | !self.mask()
    }

    pub fn contains(&self, other: &Cidr) -> bool {
        other.len >= self.len && (other.addr & self.mask()) == self.addr
    }

    pub fn overlaps(&self, other: &Cidr) -> bool {
        self.addr <= other.last() && other.addr <= self.last()
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", Ipv4Addr::from(self.addr), self.len)
    }
}

/// The first block of size `/len` inside `space` that overlaps nothing in `used`.
pub fn allocate(space: &Cidr, used: &[Cidr], len: u8) -> Option<Cidr> {
    if len < space.len || len > 32 {
        return None;
    }
    let step: u64 = 1u64 << (32 - len);
    let mut a = space.addr as u64;
    while a + step - 1 <= space.last() as u64 {
        let c = Cidr { addr: a as u32, len };
        if !used.iter().any(|u| u.overlaps(&c)) {
            return Some(c);
        }
        a += step;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_contain_overlap_allocate() {
        let s = Cidr::parse("10.0.0.0/16").unwrap();
        assert_eq!(Cidr::parse("10.0.0.5/16"), None);
        assert_eq!(Cidr::parse("10.0.0.0/33"), None);
        assert_eq!(Cidr::parse("nonsense"), None);
        let a = Cidr::parse("10.0.1.0/24").unwrap();
        assert!(s.contains(&a));
        assert!(!a.contains(&s));
        assert!(s.overlaps(&a));
        assert!(!a.overlaps(&Cidr::parse("10.0.2.0/24").unwrap()));
        let g = allocate(&s, &[], 27).unwrap();
        assert_eq!(g.to_string(), "10.0.0.0/27");
        let f = allocate(&s, &[g], 26).unwrap();
        assert_eq!(f.to_string(), "10.0.0.64/26");
        let full = Cidr::parse("10.0.0.0/30").unwrap();
        assert_eq!(allocate(&full, &[full], 30), None);
    }
}
