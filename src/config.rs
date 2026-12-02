use laravel::config::Section;

pub const ALWAYS_MASKED: [&str; 6] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-xsrf-token",
    "x-csrf-token",
];

#[derive(Debug, Clone, Section)]
pub struct DebugbarConfig {
    #[env("DEBUGBAR_ENABLED")]
    pub enabled: Option<bool>,
    #[env("DEBUGBAR_HISTORY", default = 50)]
    pub history: usize,
    #[env("DEBUGBAR_HISTORY_HOURS", default = 24)]
    pub history_hours: u64,
    #[env("DEBUGBAR_SLOW_QUERY_MS", default = 100)]
    pub slow_query_ms: u64,
    #[env("DEBUGBAR_EDITOR", default = "vscode")]
    pub editor: String,
    #[env("DEBUGBAR_COLLECT_HEADERS", default = true)]
    pub headers: bool,
    #[env("DEBUGBAR_COLLECT_INERTIA_PROPS", default = true)]
    pub inertia_props: bool,
    #[env("DEBUGBAR_BACKTRACE", default = false)]
    pub backtrace: bool,
    #[env("DEBUGBAR_EXPLAIN", default = true)]
    pub explain: bool,
    #[env("DEBUGBAR_MASKED", separator = ",")]
    pub masked: Vec<String>,
    #[env("DEBUGBAR_STORAGE", default = "file")]
    pub storage: String,
    #[env("DEBUGBAR_REDIS_CONNECTION", default = "default")]
    pub redis_connection: String,
    #[env("DEBUGBAR_STORAGE_PATH")]
    pub storage_path: Option<String>,
    #[env("DEBUGBAR_OPEN_STORAGE")]
    pub open_storage: Option<bool>,
    #[env("DEBUGBAR_FORCE_ALLOW_ENABLE", default = false)]
    pub force_allow_enable: bool,
    #[env("DEBUGBAR_INJECT", default = true)]
    pub inject: bool,
    #[env("DEBUGBAR_ROUTE_PREFIX", default = "_debugbar")]
    pub route_prefix: String,
    #[env("DEBUGBAR_ROUTE_DOMAIN")]
    pub route_domain: Option<String>,
    #[env("DEBUGBAR_EXCEPT", separator = ",")]
    pub except: Vec<String>,
    #[env("DEBUGBAR_REMOTE_SITES_PATH")]
    pub remote_sites_path: Option<String>,
    #[env("DEBUGBAR_LOCAL_SITES_PATH")]
    pub local_sites_path: Option<String>,
    #[env("DEBUGBAR_SERVER_TIMING", default = false)]
    pub server_timing: bool,
    #[env("DEBUGBAR_CLOCKWORK", default = false)]
    pub clockwork: bool,
    #[env("DEBUGBAR_DISABLED_COLLECTORS", separator = ",")]
    pub disabled_collectors: Vec<String>,
    #[env("DEBUGBAR_COLLECT_SESSION", default = false)]
    pub session: bool,
    #[env("DEBUGBAR_COLLECT_USER", default = false)]
    pub user: bool,
    #[env("DEBUGBAR_COLLECT_BODY", default = true)]
    pub body: bool,
    #[env("DEBUGBAR_COLLECT_CONFIG", default = false)]
    pub config: bool,
    #[env("DEBUGBAR_LOG_TAIL", default = false)]
    pub log_tail: bool,
    #[env("DEBUGBAR_LOG_TAIL_LINES", default = 124)]
    pub log_tail_lines: usize,
    #[env("DEBUGBAR_BACKTRACE_FRAMES", default = 5)]
    pub backtrace_frames: usize,
    #[env("DEBUGBAR_BACKTRACE_EXCLUDE", separator = ",")]
    pub backtrace_exclude: Vec<String>,
    #[env("DEBUGBAR_QUERY_SOFT_LIMIT", default = 100)]
    pub query_soft_limit: usize,
    #[env("DEBUGBAR_QUERY_HARD_LIMIT", default = 500)]
    pub query_hard_limit: usize,
    #[env("DEBUGBAR_ONLY_SLOW_QUERIES", default = false)]
    pub only_slow_queries: bool,
    #[env("DEBUGBAR_QUERY_EXCLUDE_PATHS", separator = ",")]
    pub query_exclude_paths: Vec<String>,
    #[env("DEBUGBAR_TIMELINE_QUERIES", default = false)]
    pub timeline_queries: bool,
    #[env("DEBUGBAR_SHOW_QUERY_RESULT", default = false)]
    pub show_query_result: bool,
    #[env("DEBUGBAR_VIEW_EXCLUDE", separator = ",")]
    pub view_exclude: Vec<String>,
}

impl DebugbarConfig {
    pub fn collects(&self, collector: &str) -> bool {
        !self
            .disabled_collectors
            .iter()
            .any(|disabled| disabled.trim().eq_ignore_ascii_case(collector))
    }

    pub fn prefix(&self) -> String {
        format!("/{}", self.route_prefix.trim_matches('/'))
    }

    pub fn editor_root(&self, root: &str) -> String {
        match (&self.remote_sites_path, &self.local_sites_path) {
            (Some(remote), Some(local)) if root.starts_with(remote.as_str()) => {
                format!("{local}{}", &root[remote.len()..])
            }
            _ => root.to_owned(),
        }
    }

    pub fn allows_history_from(&self, ip: std::net::IpAddr) -> bool {
        self.open_storage.unwrap_or_else(|| is_local(ip))
    }

    pub fn allows_record_from(&self, ip: std::net::IpAddr) -> bool {
        self.open_storage == Some(true) || is_local(ip)
    }

    pub fn is_masked(&self, name: &str) -> bool {
        ALWAYS_MASKED.iter().any(|masked| masked.eq_ignore_ascii_case(name))
            || self
                .masked
                .iter()
                .any(|masked| masked.trim().eq_ignore_ascii_case(name))
    }
}

fn is_local(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        std::net::IpAddr::V6(ip) => {
            ip.is_loopback() || ip.is_unique_local() || ip.to_ipv4_mapped().is_some_and(|ip| is_local(ip.into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_local;

    #[test]
    fn loopback_and_private_addresses_are_local() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.9",
            "172.16.0.1",
            "::1",
            "fd00::1",
            "::ffff:192.168.1.1",
        ] {
            assert!(is_local(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "2001:4860:4860::8888"] {
            assert!(!is_local(ip.parse().unwrap()), "{ip}");
        }
    }
}
