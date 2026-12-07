//! User-facing text in every supported language.
//!
//! The language follows the Windows display language. Set `DNS_SWITCHER_LANG`
//! (for example `en` or `pt-BR`) to override it.
//!
//! To add a language: add a variant to [`Lang`], match it in [`Lang::from_tag`],
//! and write one more [`Strings`] constant. The struct makes the compiler
//! reject a translation that misses a string.

use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    PtBr,
}

impl Lang {
    /// Maps a BCP 47 tag such as `pt-BR`, `pt_PT` or `en-US` to a supported language.
    pub fn from_tag(tag: &str) -> Lang {
        let primary = tag.trim().split(['-', '_', '.']).next().unwrap_or("").to_ascii_lowercase();
        match primary.as_str() {
            "pt" => Lang::PtBr,
            _ => Lang::En,
        }
    }

    pub fn detect() -> Lang {
        if let Ok(v) = std::env::var("DNS_SWITCHER_LANG") {
            if !v.trim().is_empty() {
                return Lang::from_tag(&v);
            }
        }
        sys_locale::get_locale().map(|l| Lang::from_tag(&l)).unwrap_or(Lang::En)
    }

    pub fn strings(self) -> &'static Strings {
        match self {
            Lang::En => &EN,
            Lang::PtBr => &PT_BR,
        }
    }
}

static CURRENT: OnceLock<Lang> = OnceLock::new();

/// The strings for the language detected at first use.
pub fn tr() -> &'static Strings {
    CURRENT.get_or_init(Lang::detect).strings()
}

/// Replaces `{0}`, `{1}`… in `template` with `args`.
/// Single pass, so an argument that itself contains `{1}` is left alone.
pub fn fill(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let slot = after
            .find('}')
            .and_then(|end| after[..end].parse::<usize>().ok().map(|i| (i, end)))
            .and_then(|(i, end)| args.get(i).map(|a| (a, end)));
        match slot {
            Some((a, end)) => {
                out.push_str(&a.to_string());
                rest = &after[end + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub struct Strings {
    // Header and network bar
    pub tagline: &'static str,
    pub mode_simple: &'static str,
    pub mode_advanced: &'static str,
    pub network: &'static str,
    pub refresh_adapters: &'static str,
    pub dns_in_use: &'static str,
    pub automatic: &'static str,

    // Simple mode
    pub pick_dns: &'static str,
    pub metrics_legend: &'static str,
    pub your_provider: &'static str,
    pub provider_tag: &'static str,
    pub provider_hover: &'static str,
    pub in_use_badge: &'static str,
    pub current_dns: &'static str,
    pub fastest_badge: &'static str,
    /// Taglines for `providers::QUICK`, in the same order.
    pub quick_tags: [&'static str; 5],
    pub metric_cold: &'static str,
    pub metric_sites: &'static str,
    pub no_reply: &'static str,
    pub testing_row: &'static str,

    // Buttons
    pub apply: &'static str,
    pub use_automatic: &'static str,
    pub use_automatic_tip: &'static str,
    pub find_fastest: &'static str,
    pub flush_cache: &'static str,
    pub restore_default: &'static str,

    // Advanced mode
    pub group_titles: [&'static str; 3],
    pub ipv6: &'static str,
    pub custom_dns: &'static str,
    pub dns1: &'static str,
    pub dns2: &'static str,
    pub col_server: &'static str,
    pub col_addresses: &'static str,
    pub col_median: &'static str,
    pub col_median_tip: &'static str,
    pub col_p95_tip: &'static str,
    pub col_jitter: &'static str,
    pub col_jitter_tip: &'static str,
    pub col_loss: &'static str,
    pub col_loss_tip: &'static str,
    pub col_cold: &'static str,
    pub col_cold_tip: &'static str,
    pub col_cdn_tip: &'static str,
    pub col_location: &'static str,
    pub col_location_tip: &'static str,
    pub unknown: &'static str,
    pub unknown_tip: &'static str,
    pub cold_lookups: &'static str,
    pub no_connection: &'static str,
    pub fetches_from: &'static str,
    pub anycast_site: &'static str,

    // Status bar
    pub ready: &'static str,
    pub enter_dns: &'static str,
    pub no_adapter: &'static str,
    pub applying: &'static str,
    pub restoring: &'static str,
    pub flushing: &'static str,
    pub testing: &'static str,
    pub no_answer: &'static str,
    pub applied: &'static str,
    pub restored: &'static str,
    pub flushed: &'static str,
    pub local_domain_warning: &'static str,
    pub best_provider: &'static str,
    pub best_server: &'static str,
    pub speed_summary: &'static str,
    pub speed_sites: &'static str,
    pub speed_from: &'static str,
    pub tray_still_running: &'static str,
    pub tray_unavailable: &'static str,

    // Tray menu
    pub tray_open: &'static str,
    pub tray_use: &'static str,
    pub tray_automatic: &'static str,
    pub tray_fastest: &'static str,
    pub tray_flush: &'static str,
    pub tray_startup: &'static str,
    pub tray_check_updates: &'static str,
    pub tray_auto_update: &'static str,
    pub tray_quit: &'static str,
    pub tray_using: &'static str,
    pub tray_using_provider: &'static str,
    pub tray_using_ms: &'static str,
    pub tray_flushed: &'static str,
    pub tray_starts: &'static str,
    pub tray_wont_start: &'static str,
    pub tray_checking: &'static str,
}

pub const EN: Strings = Strings {
    tagline: "Change your DNS in one click: faster browsing, fewer blocks.",
    mode_simple: "Simple",
    mode_advanced: "Advanced",
    network: "NETWORK",
    refresh_adapters: "Refresh adapters",
    dns_in_use: "DNS IN USE",
    automatic: "Automatic",

    pick_dns: "Pick a DNS",
    metrics_legend: "lookup · cold · sites · resolving from",
    your_provider: "Your provider",
    provider_tag: "automatic",
    provider_hover: "The DNS your router or internet provider hands out. Choosing it switches the adapter back to automatic.",
    in_use_badge: "IN USE",
    current_dns: "Current DNS",
    fastest_badge: "FASTEST",
    quick_tags: ["fast & private", "reliable", "blocks malware", "blocks ads", "family friendly"],
    metric_cold: "cold",
    metric_sites: "sites",
    no_reply: "no reply",
    testing_row: "testing…",

    apply: "Apply DNS",
    use_automatic: "Use automatic",
    use_automatic_tip: "Restore your provider's default DNS",
    find_fastest: "Find fastest",
    flush_cache: "Flush cache",
    restore_default: "Restore default",

    group_titles: ["Default", "Secure", "Family Safe"],
    ipv6: "IPv6",
    custom_dns: "Custom DNS",
    dns1: "DNS 1",
    dns2: "DNS 2",
    col_server: "DNS SERVER",
    col_addresses: "PRIMARY / SECONDARY",
    col_median: "MEDIAN",
    col_median_tip: "Middle value of {0} cached lookups of {1}",
    col_p95_tip: "Slowest of the cached lookups (95th percentile)",
    col_jitter: "JITTER",
    col_jitter_tip: "Average change between consecutive lookups",
    col_loss: "LOSS",
    col_loss_tip: "Lookups with no reply within {0} ms",
    col_cold: "COLD",
    col_cold_tip: "Median of 3 lookups of random names the resolver has never seen, so it must fetch them from the authoritative servers. This is the delay on sites you open for the first time. Ranking weighs it equally with the cached lookup.",
    col_cdn_tip: "Time to connect to the servers this resolver picks for big CDNs ({0}). A resolver that answers fast but sends you to another region or country shows a high number here. Ranking uses lookup time plus this.",
    col_location: "LOCATION",
    col_location_tip: "Where this resolver fetches names from: the address it uses to reach the internet (whoami.akamai.net), geolocated with ipinfo.io or ipwho.is. Hover a cell for the address, the network and the anycast site the resolver reports.",
    unknown: "unknown",
    unknown_tip: "The resolver's location could not be found.",
    cold_lookups: "Cold lookups",
    no_connection: "no connection",
    fetches_from: "Fetches names from {0}",
    anycast_site: "Anycast site: {0}",

    ready: "Ready. Pick a DNS and press Apply.",
    enter_dns: "Enter a DNS address first.",
    no_adapter: "No network adapter found.",
    applying: "Applying DNS…",
    restoring: "Restoring automatic DNS…",
    flushing: "Flushing DNS cache…",
    testing: "Testing DNS servers… {0}/{1}",
    no_answer: "No DNS server answered. Check your connection.",
    applied: "DNS changed to {0} on \"{1}\".",
    restored: "Automatic DNS restored on \"{0}\".",
    flushed: "DNS cache flushed.",
    local_domain_warning: "Names on your local network (*.{0}) may stop resolving; use automatic DNS to undo.",
    best_provider: "Your provider's DNS is fastest ({0}): {1}. Press Apply to keep automatic DNS.",
    best_server: "{0} is fastest: {1}, {2}% loss. Press Apply to use it.",
    speed_summary: "{0} ms cached, {1} ms cold",
    speed_sites: ", {0} ms to sites",
    speed_from: ", resolving from {0}",
    tray_still_running: "Still running here. Right-click for quick switching.",
    tray_unavailable: "Tray icon unavailable: {0}",

    tray_open: "Open DNS Switcher",
    tray_use: "Use {0}",
    tray_automatic: "Automatic (your provider's DNS)",
    tray_fastest: "Find fastest and use it",
    tray_flush: "Flush DNS cache",
    tray_startup: "Start with Windows",
    tray_check_updates: "Check for updates",
    tray_auto_update: "Update automatically",
    tray_quit: "Quit",
    tray_using: "Using {0}",
    tray_using_provider: "Using your provider's DNS",
    tray_using_ms: "Using {0} ({1} ms median)",
    tray_flushed: "DNS cache flushed",
    tray_starts: "Starts with Windows",
    tray_wont_start: "Won't start with Windows",
    tray_checking: "Checking for updates…",
};

pub const PT_BR: Strings = Strings {
    tagline: "Troque seu DNS com um clique: navegação mais rápida, menos bloqueios.",
    mode_simple: "Simples",
    mode_advanced: "Avançado",
    network: "REDE",
    refresh_adapters: "Atualizar adaptadores",
    dns_in_use: "DNS EM USO",
    automatic: "Automático",

    pick_dns: "Escolha um DNS",
    metrics_legend: "consulta · fria · sites · resolve a partir de",
    your_provider: "Seu provedor",
    provider_tag: "automático",
    provider_hover: "O DNS que seu roteador ou provedor de internet entrega. Escolher ele volta o adaptador para o modo automático.",
    in_use_badge: "EM USO",
    current_dns: "DNS atual",
    fastest_badge: "MAIS RÁPIDO",
    quick_tags: ["rápido e privado", "confiável", "bloqueia malware", "bloqueia anúncios", "para a família"],
    metric_cold: "fria",
    metric_sites: "sites",
    no_reply: "sem resposta",
    testing_row: "testando…",

    apply: "Aplicar DNS",
    use_automatic: "Usar automático",
    use_automatic_tip: "Volta para o DNS padrão do seu provedor",
    find_fastest: "Achar o mais rápido",
    flush_cache: "Limpar cache",
    restore_default: "Restaurar padrão",

    group_titles: ["Padrão", "Seguro", "Família"],
    ipv6: "IPv6",
    custom_dns: "DNS personalizado",
    dns1: "DNS 1",
    dns2: "DNS 2",
    col_server: "SERVIDOR DNS",
    col_addresses: "PRIMÁRIO / SECUNDÁRIO",
    col_median: "MEDIANA",
    col_median_tip: "Valor do meio de {0} consultas em cache de {1}",
    col_p95_tip: "A mais lenta das consultas em cache (percentil 95)",
    col_jitter: "JITTER",
    col_jitter_tip: "Variação média entre consultas seguidas",
    col_loss: "PERDA",
    col_loss_tip: "Consultas sem resposta em até {0} ms",
    col_cold: "FRIA",
    col_cold_tip: "Mediana de 3 consultas de nomes aleatórios que o resolvedor nunca viu, então ele precisa buscá-los nos servidores autoritativos. É a demora nos sites que você abre pela primeira vez. O ranking dá a ela o mesmo peso da consulta em cache.",
    col_cdn_tip: "Tempo para conectar nos servidores que este resolvedor escolhe para as grandes CDNs ({0}). Um resolvedor que responde rápido mas manda você para outra região ou país mostra um número alto aqui. O ranking usa o tempo de consulta mais este.",
    col_location: "LOCAL",
    col_location_tip: "De onde este resolvedor busca os nomes: o endereço que ele usa para sair para a internet (whoami.akamai.net), geolocalizado com ipinfo.io ou ipwho.is. Passe o mouse na célula para ver o endereço, a rede e o site anycast que o resolvedor informa.",
    unknown: "desconhecido",
    unknown_tip: "Não foi possível descobrir a localização do resolvedor.",
    cold_lookups: "Consultas frias",
    no_connection: "sem conexão",
    fetches_from: "Busca nomes a partir de {0}",
    anycast_site: "Site anycast: {0}",

    ready: "Pronto. Escolha um DNS e clique em Aplicar.",
    enter_dns: "Digite um endereço de DNS primeiro.",
    no_adapter: "Nenhum adaptador de rede encontrado.",
    applying: "Aplicando DNS…",
    restoring: "Voltando para o DNS automático…",
    flushing: "Limpando o cache de DNS…",
    testing: "Testando servidores DNS… {0}/{1}",
    no_answer: "Nenhum servidor DNS respondeu. Verifique sua conexão.",
    applied: "DNS alterado para {0} em \"{1}\".",
    restored: "DNS automático restaurado em \"{0}\".",
    flushed: "Cache de DNS limpo.",
    local_domain_warning: "Nomes da sua rede local (*.{0}) podem parar de resolver; use o DNS automático para desfazer.",
    best_provider: "O DNS do seu provedor é o mais rápido ({0}): {1}. Clique em Aplicar para manter o DNS automático.",
    best_server: "{0} é o mais rápido: {1}, {2}% de perda. Clique em Aplicar para usar.",
    speed_summary: "{0} ms em cache, {1} ms fria",
    speed_sites: ", {0} ms até os sites",
    speed_from: ", resolvendo a partir de {0}",
    tray_still_running: "Continuo rodando aqui. Clique com o botão direito para trocar rápido.",
    tray_unavailable: "Ícone da bandeja indisponível: {0}",

    tray_open: "Abrir o DNS Switcher",
    tray_use: "Usar {0}",
    tray_automatic: "Automático (DNS do seu provedor)",
    tray_fastest: "Achar o mais rápido e usar",
    tray_flush: "Limpar cache de DNS",
    tray_startup: "Iniciar com o Windows",
    tray_check_updates: "Procurar atualizações",
    tray_auto_update: "Atualizar automaticamente",
    tray_quit: "Sair",
    tray_using: "Usando {0}",
    tray_using_provider: "Usando o DNS do seu provedor",
    tray_using_ms: "Usando {0} ({1} ms de mediana)",
    tray_flushed: "Cache de DNS limpo",
    tray_starts: "Inicia com o Windows",
    tray_wont_start: "Não vai iniciar com o Windows",
    tray_checking: "Procurando atualizações…",
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{GROUPS, QUICK};

    #[test]
    fn tags_map_to_languages() {
        assert_eq!(Lang::from_tag("pt-BR"), Lang::PtBr);
        assert_eq!(Lang::from_tag("pt_PT"), Lang::PtBr);
        assert_eq!(Lang::from_tag("PT"), Lang::PtBr);
        assert_eq!(Lang::from_tag("en-US"), Lang::En);
        assert_eq!(Lang::from_tag("de-DE"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::En);
        assert_eq!(Lang::from_tag("C.UTF-8"), Lang::En);
    }

    #[test]
    fn lists_match_providers() {
        for s in [&EN, &PT_BR] {
            assert_eq!(s.quick_tags.len(), QUICK.len());
            assert_eq!(s.group_titles.len(), GROUPS.len());
        }
    }

    #[test]
    fn placeholders_survive_translation() {
        let pairs = [
            (EN.testing, PT_BR.testing),
            (EN.applied, PT_BR.applied),
            (EN.restored, PT_BR.restored),
            (EN.local_domain_warning, PT_BR.local_domain_warning),
            (EN.fetches_from, PT_BR.fetches_from),
            (EN.tray_use, PT_BR.tray_use),
            (EN.best_provider, PT_BR.best_provider),
            (EN.best_server, PT_BR.best_server),
            (EN.speed_summary, PT_BR.speed_summary),
            (EN.tray_using_ms, PT_BR.tray_using_ms),
            (EN.col_median_tip, PT_BR.col_median_tip),
            (EN.col_loss_tip, PT_BR.col_loss_tip),
            (EN.col_cdn_tip, PT_BR.col_cdn_tip),
        ];
        for (en, pt) in pairs {
            for i in 0..4 {
                let p = format!("{{{i}}}");
                assert_eq!(en.contains(&p), pt.contains(&p), "{p} in {en:?} vs {pt:?}");
            }
        }
    }

    #[test]
    fn fill_replaces_in_order() {
        assert_eq!(fill("{0} of {1}, {0}", &[&3, &"x"]), "3 of x, 3");
        assert_eq!(fill("no args", &[]), "no args");
        assert_eq!(fill("{0} and {1}", &[&"Wi-Fi {1}", &"8.8.8.8"]), "Wi-Fi {1} and 8.8.8.8");
        assert_eq!(fill("{9} {x} {", &[&1]), "{9} {x} {");
    }
}
