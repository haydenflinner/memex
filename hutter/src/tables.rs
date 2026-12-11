//! Fixed tables shared by the model. Each is built at startup by integer
//! arithmetic only, so the Mimas twin builds the same tables.

/// Logistic curve 4096 / (1 + e^(-x/2)) at x = -8, -7.5, ..., 8, rounded.
/// The only constants not computed here; the twin carries the same list.
pub const KNOTS: [i32; 33] = [
    1, 2, 4, 6, 10, 17, 27, 45, 74, 120, 194, 311, 488, 747, 1102, 1546, 2048, 2550, 2994, 3349,
    3608, 3785, 3902, 3976, 4022, 4051, 4069, 4079, 4086, 4090, 4092, 4094, 4095,
];

/// Bit-history count cap. The reachable (n0, n1) pairs number 216.
pub const HCAP: u32 = 30;

pub struct Tables {
    /// stretch: 12-bit probability -> logit in 1/256 units, -2047..2047.
    pub st: Vec<i16>,
    /// Adaptation rate for a count n: 2^17 / (2n + 3), 16-bit scale.
    pub dt: Vec<u16>,
    /// Bit-history transitions: next[state][bit].
    pub next: Vec<[u8; 2]>,
    /// (n0, n1) of each state.
    pub counts: Vec<(u32, u32)>,
}

/// squash: logit (1/256 units) -> 12-bit probability, by linear
/// interpolation between the 33 knots.
#[inline]
pub fn squash(_tb: &Tables, d: i32) -> i32 {
    let d = d.clamp(-2047, 2047);
    let w = d & 127;
    let i = ((d >> 7) + 16) as usize;
    (KNOTS[i] * (128 - w) + KNOTS[i + 1] * w + 64) >> 7
}

#[inline]
pub fn stretch(tb: &Tables, p: i32) -> i32 {
    tb.st[p as usize] as i32
}

/// Discount for the opposite count when a bit arrives: keep a little
/// memory of the old evidence, but let the new bit dominate soon.
fn discount(n: u32) -> u32 {
    if n > 2 { n / 2 + 1 } else { n }
}

impl Tables {
    pub fn new() -> Self {
        let mut tb = Tables { st: vec![0; 4096], dt: vec![0; 1024], next: Vec::new(), counts: Vec::new() };
        // stretch as the inverse of squash: the smallest x whose squash
        // reaches p, filled upward
        let mut pi = 0usize;
        for x in -2047..=2047 {
            let v = squash(&tb, x) as usize;
            for j in pi..=v {
                tb.st[j] = x as i16;
            }
            pi = v + 1;
        }
        for j in pi..4096 {
            tb.st[j] = 2047;
        }
        for n in 0..1024u32 {
            tb.dt[n as usize] = ((1u32 << 17) / (2 * n + 3)) as u16;
        }
        // bit histories: breadth-first from (0, 0), bit 0 before bit 1,
        // ids in discovery order
        let mut ids: std::collections::HashMap<(u32, u32), u8> = Default::default();
        let mut q: Vec<(u32, u32)> = vec![(0, 0)];
        ids.insert((0, 0), 0);
        let mut i = 0;
        let mut next: Vec<[u8; 2]> = Vec::new();
        while i < q.len() {
            let (a, b) = q[i];
            let mut nx = [0u8; 2];
            for y in 0..2 {
                let s = if y == 0 { ((a + 1).min(HCAP), discount(b)) } else { (discount(a), (b + 1).min(HCAP)) };
                let id = match ids.get(&s) {
                    Some(&id) => id,
                    None => {
                        let id = q.len() as u8;
                        ids.insert(s, id);
                        q.push(s);
                        id
                    }
                };
                nx[y] = id;
            }
            next.push(nx);
            i += 1;
        }
        assert!(q.len() <= 256);
        while next.len() < 256 {
            next.push([0, 0]);
        }
        tb.counts = q;
        tb.next = next;
        tb
    }

    /// A state's starting probability of a 1: (2 n1 + 1) / (2 (n0 + n1) + 2).
    pub fn state_p0(&self, s: usize) -> u16 {
        match self.counts.get(s) {
            Some(&(n0, n1)) => ((2 * n1 + 1) * 65536 / (2 * (n0 + n1) + 2)).min(65535) as u16,
            None => 32768,
        }
    }
}

impl Default for Tables {
    fn default() -> Self {
        Tables::new()
    }
}
