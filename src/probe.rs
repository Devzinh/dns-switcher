use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const WARM_DOMAIN: &str = "www.google.com";
pub const COLD_PARENT: &str = "google.com";
// Answers depend on the resolver's location; anycast-only sites (Google, Cloudflare) can't tell resolvers apart.
pub const CDN_HOSTS: [&str; 3] = ["www.akamai.com", "www.microsoft.com", "www.amazon.com"];
const CDN_PORT: u16 = 443;
const CDN_CONNECT_MS: u64 = 1000;
const CDN_MISSING_PENALTY: u32 = 1000;
pub const SAMPLES: usize = 5;
pub const COLD_SAMPLES: usize = 3;
pub const TIMEOUT_MS: u64 = 500;
// A cold lookup walks the hierarchy from the root, so it legitimately takes longer.
pub const COLD_TIMEOUT_MS: u64 = 2000;
const WHOAMI_HOST: &str = "whoami.akamai.net";
const GAP_MS: u64 = 80;

const TYPE_A: u16 = 1;
const TYPE_TXT: u16 = 16;
const CLASS_IN: u16 = 1;
const CLASS_CH: u16 = 3;

#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub samples: Vec<Option<u32>>,
    pub cold: Vec<Option<u32>>,
    pub site: Option<String>,
    pub egress: Option<Ipv4Addr>,
    pub location: Option<crate::geo::Location>,
    pub cdn: Option<u32>,
    pub cdn_detail: Vec<(&'static str, Ipv4Addr, Option<u32>)>,
}

impl Probe {
    fn answered(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.samples.iter().flatten().copied().collect();
        v.sort_unstable();
        v
    }

    pub fn median(&self) -> Option<u32> {
        median_of(&self.samples)
    }

    pub fn cold_median(&self) -> Option<u32> {
        median_of(&self.cold)
    }

    /// Geolocated city and country. The anycast site name is not used here:
    /// resolvers report internal names such as "res701.qrio1", which belong in a tooltip.
    pub fn place(&self) -> Option<String> {
        self.location.as_ref().map(|l| l.short()).filter(|p| !p.is_empty())
    }

    pub fn p95(&self) -> Option<u32> {
        let v = self.answered();
        if v.is_empty() {
            return None;
        }
        let rank = ((0.95 * v.len() as f64).ceil() as usize).max(1);
        Some(v[rank - 1])
    }

    pub fn jitter(&self) -> Option<u32> {
        let seq: Vec<u32> = self.samples.iter().flatten().copied().collect();
        if seq.len() < 2 {
            return None;
        }
        let sum: u32 = seq.windows(2).map(|w| w[0].abs_diff(w[1])).sum();
        Some((sum as f32 / (seq.len() - 1) as f32).round() as u32)
    }

    pub fn loss_pct(&self) -> u32 {
        if self.samples.is_empty() {
            return 100;
        }
        let lost = self.samples.iter().filter(|s| s.is_none()).count();
        (lost * 100 / self.samples.len()) as u32
    }

    pub fn score(&self, use_cdn: bool) -> Option<u32> {
        let warm = self.median()?;
        let cold = self.cold_median().unwrap_or(COLD_TIMEOUT_MS as u32);
        let lookup = (warm + cold) / 2;
        Some(if use_cdn { lookup + self.cdn.unwrap_or(CDN_MISSING_PENALTY) } else { lookup })
    }

    pub fn rank_key(&self, use_cdn: bool) -> Option<(bool, u32, u32)> {
        let score = self.score(use_cdn)?;
        Some((self.loss_pct() > 20, score, self.p95().unwrap_or(score)))
    }
}

fn median_of(samples: &[Option<u32>]) -> Option<u32> {
    let mut v: Vec<u32> = samples.iter().flatten().copied().collect();
    v.sort_unstable();
    match v.len() {
        0 => None,
        n if n % 2 == 1 => Some(v[n / 2]),
        n => Some((v[n / 2 - 1] + v[n / 2]) / 2),
    }
}

pub fn best(probes: &[Option<Probe>]) -> Option<usize> {
    let use_cdn = probes.iter().flatten().any(|p| p.cdn.is_some());
    probes
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.as_ref()?.rank_key(use_cdn).map(|k| (k, i)))
        .min()
        .map(|(_, i)| i)
}

pub fn probe(server: &str) -> Probe {
    let Ok(ip) = server.trim().parse::<IpAddr>() else {
        return Probe { samples: vec![None; SAMPLES], ..Default::default() };
    };
    let timeout = Duration::from_millis(TIMEOUT_MS);
    let mut samples = Vec::with_capacity(SAMPLES);
    for i in 0..SAMPLES {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(GAP_MS));
        }
        samples.push(exchange(ip, WARM_DOMAIN, TYPE_A, CLASS_IN, timeout).map(|(ms, _)| ms));
    }
    let cold: Vec<Option<u32>> = (0..COLD_SAMPLES)
        .map(|_| {
            let name = format!("{}.{}", random_label(), COLD_PARENT);
            exchange(ip, &name, TYPE_A, CLASS_IN, Duration::from_millis(COLD_TIMEOUT_MS)).map(|(ms, _)| ms)
        })
        .collect();
    let egress = resolve_a(ip, WHOAMI_HOST);
    let location = egress.and_then(crate::geo::locate);
    let site = exchange(ip, "id.server", TYPE_TXT, CLASS_CH, timeout)
        .and_then(|(_, reply)| first_txt(&reply))
        .filter(|s| !s.trim().is_empty());
    let cdn_detail: Vec<_> = CDN_HOSTS
        .iter()
        .filter_map(|h| resolve_a(ip, h).map(|a| (*h, a, connect_ms(a))))
        .collect();
    let mut times: Vec<u32> = cdn_detail.iter().filter_map(|(_, _, ms)| *ms).collect();
    times.sort_unstable();
    let cdn = times.get(times.len() / 2).copied().filter(|_| !times.is_empty());
    Probe { samples, cold, site, egress, location, cdn, cdn_detail }
}

pub fn resolve_a(server: IpAddr, host: &str) -> Option<Ipv4Addr> {
    exchange(server, host, TYPE_A, CLASS_IN, Duration::from_millis(TIMEOUT_MS)).and_then(|(_, r)| first_a(&r))
}

fn connect_ms(ip: Ipv4Addr) -> Option<u32> {
    let addr = SocketAddr::new(IpAddr::V4(ip), CDN_PORT);
    (0..2)
        .filter_map(|_| {
            let start = Instant::now();
            TcpStream::connect_timeout(&addr, Duration::from_millis(CDN_CONNECT_MS))
                .ok()
                .map(|_| start.elapsed().as_millis() as u32)
        })
        .min()
}

fn exchange(ip: IpAddr, name: &str, qtype: u16, qclass: u16, timeout: Duration) -> Option<(u32, Vec<u8>)> {
    let bind = if ip.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
    let sock = UdpSocket::bind(bind).ok()?;
    sock.connect(SocketAddr::new(ip, 53)).ok()?;
    let id = random_u64() as u16;
    let query = build_query(id, name, qtype, qclass)?;
    let start = Instant::now();
    sock.send(&query).ok()?;
    let mut buf = [0u8; 1232];
    loop {
        let left = timeout.checked_sub(start.elapsed())?;
        sock.set_read_timeout(Some(left.max(Duration::from_millis(1)))).ok()?;
        let n = sock.recv(&mut buf).ok()?;
        if is_reply_to(&buf[..n], id) {
            return Some((start.elapsed().as_millis() as u32, buf[..n].to_vec()));
        }
    }
}

pub fn build_query(id: u16, name: &str, qtype: u16, qclass: u16) -> Option<Vec<u8>> {
    let mut q = Vec::with_capacity(18 + name.len());
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00]);
    q.extend_from_slice(&[0x00, 0x01]);
    q.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&qtype.to_be_bytes());
    q.extend_from_slice(&qclass.to_be_bytes());
    Some(q)
}

fn is_reply_to(msg: &[u8], id: u16) -> bool {
    msg.len() >= 12 && u16::from_be_bytes([msg[0], msg[1]]) == id && msg[2] & 0x80 != 0
}

fn answers(msg: &[u8]) -> Option<Vec<(u16, &[u8])>> {
    if msg.len() < 12 {
        return None;
    }
    let qd = u16::from_be_bytes([msg[4], msg[5]]) as usize;
    let an = u16::from_be_bytes([msg[6], msg[7]]) as usize;
    let mut pos = 12;
    for _ in 0..qd {
        pos = skip_name(msg, pos)? + 4;
    }
    let mut out = Vec::with_capacity(an);
    for _ in 0..an {
        pos = skip_name(msg, pos)?;
        let head = msg.get(pos..pos + 10)?;
        let rtype = u16::from_be_bytes([head[0], head[1]]);
        let rdlen = u16::from_be_bytes([head[8], head[9]]) as usize;
        pos += 10;
        out.push((rtype, msg.get(pos..pos + rdlen)?));
        pos += rdlen;
    }
    Some(out)
}

pub fn first_a(msg: &[u8]) -> Option<Ipv4Addr> {
    answers(msg)?
        .into_iter()
        .find(|(t, d)| *t == TYPE_A && d.len() == 4)
        .map(|(_, d)| Ipv4Addr::new(d[0], d[1], d[2], d[3]))
}

pub fn first_txt(msg: &[u8]) -> Option<String> {
    let (_, rdata) = answers(msg)?.into_iter().find(|(t, _)| *t == TYPE_TXT)?;
    let mut out = String::new();
    let mut i = 0;
    while i < rdata.len() {
        let len = rdata[i] as usize;
        out.push_str(&String::from_utf8_lossy(rdata.get(i + 1..i + 1 + len)?));
        i += 1 + len;
    }
    Some(out)
}

fn skip_name(msg: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        let len = *msg.get(pos)?;
        match len {
            0 => return Some(pos + 1),
            l if l & 0xC0 == 0xC0 => return Some(pos + 2),
            l => pos += 1 + l as usize,
        }
    }
}

fn random_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    h.write_u128(now.as_nanos());
    h.finish()
}

fn random_label() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut x = random_u64();
    (0..12)
        .map(|_| {
            let c = ALPHABET[(x % 36) as usize] as char;
            x /= 36;
            if x == 0 {
                x = random_u64();
            }
            c
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(samples: &[Option<u32>]) -> Probe {
        Probe { samples: samples.to_vec(), ..Default::default() }
    }

    #[test]
    fn query_matches_rfc1035_layout() {
        let q = build_query(0x1234, "www.google.com", TYPE_A, CLASS_IN).unwrap();
        let expected: Vec<u8> = vec![
            0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0,
            3, b'w', b'w', b'w', 6, b'g', b'o', b'o', b'g', b'l', b'e', 3, b'c', b'o', b'm', 0,
            0x00, 0x01, 0x00, 0x01,
        ];
        assert_eq!(q, expected);
    }

    #[test]
    fn query_rejects_bad_labels() {
        assert!(build_query(1, "a..b", TYPE_A, CLASS_IN).is_none());
        assert!(build_query(1, &"x".repeat(64), TYPE_A, CLASS_IN).is_none());
    }

    #[test]
    fn reply_check_needs_id_and_qr() {
        let mut m = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0];
        assert!(is_reply_to(&m, 0x1234));
        assert!(!is_reply_to(&m, 0x1235));
        m[2] = 0x01;
        assert!(!is_reply_to(&m, 0x1234));
        assert!(!is_reply_to(&m[..8], 0x1234));
    }

    #[test]
    fn parses_txt_with_compressed_owner() {
        let mut m = vec![0xab, 0xcd, 0x84, 0x00, 0, 1, 0, 1, 0, 0, 0, 0];
        m.extend(build_query(0, "id.server", TYPE_TXT, CLASS_CH).unwrap()[12..].iter());
        m.extend_from_slice(&[0xC0, 0x0C, 0, 16, 0, 3, 0, 0, 0, 0]);
        m.extend_from_slice(&[0, 4, 3, b'G', b'R', b'U']);
        assert_eq!(first_txt(&m).as_deref(), Some("GRU"));
    }

    #[test]
    fn parses_a_after_cname() {
        let mut m = vec![0, 1, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
        m.extend(build_query(0, "www.akamai.com", TYPE_A, CLASS_IN).unwrap()[12..].iter());
        m.extend_from_slice(&[0xC0, 0x0C, 0, 5, 0, 1, 0, 0, 0, 60, 0, 3, 1, b'x', 0]);
        m.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 23, 45, 67, 89]);
        assert_eq!(first_a(&m), Some(Ipv4Addr::new(23, 45, 67, 89)));
        assert_eq!(first_a(&m[..m.len() - 2]), None);
    }

    #[test]
    fn txt_parser_survives_truncation() {
        let mut m = vec![0, 0, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 0];
        m.extend(build_query(0, "id.server", TYPE_TXT, CLASS_CH).unwrap()[12..].iter());
        m.extend_from_slice(&[0xC0, 0x0C, 0, 16, 0, 3]);
        assert_eq!(first_txt(&m), None);
    }

    #[test]
    fn stats() {
        let x = p(&[Some(10), Some(30), None, Some(12), Some(14)]);
        assert_eq!(x.median(), Some(13));
        assert_eq!(x.p95(), Some(30));
        assert_eq!(x.jitter(), Some(13));
        assert_eq!(x.loss_pct(), 20);
        assert_eq!(p(&[None, None]).median(), None);
        assert_eq!(p(&[None, None]).loss_pct(), 100);
    }

    #[test]
    fn ranking_counts_cdn_distance() {
        let mut fast_far = p(&[Some(5); 5]);
        fast_far.cold = vec![Some(60); 3];
        fast_far.cdn = Some(180);
        let mut near = p(&[Some(12); 5]);
        near.cold = vec![Some(60); 3];
        near.cdn = Some(8);
        let mut unmeasured = p(&[Some(3); 5]);
        unmeasured.cold = vec![Some(60); 3];
        assert_eq!(best(&[Some(fast_far.clone()), Some(near), Some(unmeasured)]), Some(1));
        fast_far.cdn = None;
        let mut slower = p(&[Some(9); 5]);
        slower.cold = vec![Some(60); 3];
        assert_eq!(best(&[Some(slower), Some(fast_far)]), Some(1));
    }

    #[test]
    fn cold_lookups_count_in_ranking() {
        let mut cached_only = p(&[Some(1); 5]);
        cached_only.cold = vec![Some(116), Some(120), Some(110)];
        let mut balanced = p(&[Some(5); 5]);
        balanced.cold = vec![Some(61), Some(58), Some(65)];
        assert_eq!(balanced.cold_median(), Some(61));
        assert_eq!(best(&[Some(cached_only), Some(balanced)]), Some(1));
        let mut broken = p(&[Some(1); 5]);
        broken.cold = vec![None; 3];
        assert_eq!(broken.score(false), Some(1000));
    }

    #[test]
    fn ranking_prefers_reliable_then_fast() {
        let lossy_fast = p(&[Some(5), None, None, Some(5), Some(5)]);
        let steady = p(&[Some(9), Some(9), Some(10), Some(9), Some(9)]);
        let slower = p(&[Some(14); 5]);
        let probes = vec![Some(slower), Some(lossy_fast), Some(steady), None];
        assert_eq!(best(&probes), Some(2));
        assert_eq!(best(&[None, Some(p(&[None]))]), None);
    }

    #[test]
    fn random_label_is_dns_safe() {
        let l = random_label();
        assert_eq!(l.len(), 12);
        assert!(l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
        assert_ne!(random_label(), random_label());
    }

    #[test]
    #[ignore]
    fn live_cloudflare() {
        let r = probe("1.1.1.1");
        println!("{r:?} median={:?} jitter={:?}", r.median(), r.jitter());
        assert!(r.median().is_some());
    }
}
