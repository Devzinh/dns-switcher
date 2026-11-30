use std::collections::HashMap;
use std::io::Read;
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub city: String,
    pub region: String,
    pub country: String,
    pub org: String,
}

impl Location {
    pub fn short(&self) -> String {
        match (self.city.is_empty(), self.country.is_empty()) {
            (false, false) => format!("{}, {}", self.city, self.country),
            (true, false) => self.country.clone(),
            _ => self.city.clone(),
        }
    }
}

static CACHE: Mutex<Option<HashMap<Ipv4Addr, Option<Location>>>> = Mutex::new(None);

pub fn locate(ip: Ipv4Addr) -> Option<Location> {
    if ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
        return None;
    }
    if let Some(hit) = CACHE.lock().ok()?.get_or_insert_with(HashMap::new).get(&ip) {
        return hit.clone();
    }
    let found = from_ipinfo(ip).or_else(|| from_ipwho(ip));
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_with(HashMap::new).insert(ip, found.clone());
    }
    found
}

fn fetch_json(url: &str) -> Option<serde_json::Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .https_only(true)
        .user_agent(concat!("DNS-Switcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut resp = agent.get(url).call().ok()?;
    let mut buf = Vec::new();
    resp.body_mut().as_reader().take(64 * 1024).read_to_end(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn text(v: &serde_json::Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().trim().to_string()
}

pub fn parse_ipinfo(v: &serde_json::Value) -> Option<Location> {
    let loc = Location {
        city: text(v, "city"),
        region: text(v, "region"),
        country: text(v, "country"),
        org: text(v, "org"),
    };
    (!loc.country.is_empty()).then_some(loc)
}

pub fn parse_ipwho(v: &serde_json::Value) -> Option<Location> {
    if v["success"].as_bool() != Some(true) {
        return None;
    }
    let org = match (v["connection"]["asn"].as_u64(), v["connection"]["org"].as_str()) {
        (Some(asn), Some(o)) => format!("AS{asn} {o}"),
        (_, Some(o)) => o.to_string(),
        _ => String::new(),
    };
    let loc = Location { city: text(v, "city"), region: text(v, "region"), country: text(v, "country_code"), org };
    (!loc.country.is_empty()).then_some(loc)
}

fn from_ipinfo(ip: Ipv4Addr) -> Option<Location> {
    parse_ipinfo(&fetch_json(&format!("https://ipinfo.io/{ip}/json"))?)
}

fn from_ipwho(ip: Ipv4Addr) -> Option<Location> {
    parse_ipwho(&fetch_json(&format!("https://ipwho.is/{ip}"))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_providers() {
        let a = serde_json::json!({"ip":"172.68.17.70","city":"São Paulo","region":"São Paulo","country":"BR","org":"AS13335 Cloudflare, Inc."});
        assert_eq!(parse_ipinfo(&a).unwrap().short(), "São Paulo, BR");
        let b = serde_json::json!({"success":true,"city":"Rio de Janeiro","region":"Rio de Janeiro","country_code":"BR","connection":{"asn":36692,"org":"Cisco OpenDNS, LLC"}});
        let l = parse_ipwho(&b).unwrap();
        assert_eq!(l.short(), "Rio de Janeiro, BR");
        assert_eq!(l.org, "AS36692 Cisco OpenDNS, LLC");
        assert!(parse_ipwho(&serde_json::json!({"success":false})).is_none());
        assert!(parse_ipinfo(&serde_json::json!({"ip":"10.0.0.1","bogon":true})).is_none());
    }

    #[test]
    fn private_addresses_are_not_looked_up() {
        assert!(locate(Ipv4Addr::new(192, 168, 15, 1)).is_none());
    }
}
