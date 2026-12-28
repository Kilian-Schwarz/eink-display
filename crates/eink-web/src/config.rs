use std::net::IpAddr;

/// Einstellungen aus der Umgebung. Ohne `Debug`, weil Passwort und Token
/// darin stehen.
#[derive(Clone)]
pub struct Config {
    /// `DEPLOYMENT_MODE=cloud`: keine Host-Prüfung, CORS für gelistete Herkunft.
    pub cloud: bool,
    /// `EINK_ALLOWED_HOSTS`, zusätzlich zu den lokalen Namen.
    pub allowed_hosts: Vec<String>,
    /// `CORS_ALLOWED_ORIGINS`, nur im Cloud-Betrieb.
    pub cors_origins: Vec<String>,
    /// `EINK_CLIENT_TOKEN`; leer = die Client-Endpunkte brauchen eine Sitzung.
    pub client_token: String,
    pub cookie_secure: bool,
    /// `EINK_MANAGE_DEVICE`: SD-Image, Passwort ist Pflicht.
    pub manage_device: bool,
    pub admin_password: String,
    pub hass_url: String,
    pub hass_token: String,
    /// Adresse des Rahmens im eigenen Hotspot.
    pub hotspot_ip: IpAddr,
    pub bcrypt_cost: u32,
    pub version: String,
    /// Direkte Verbindung im eigenen Netz; `EINK_DIREKT=0` schaltet sie ab.
    pub direkt: bool,
    /// Anschluss dieser Oberfläche, nennt der Gruß im Heimnetz.
    pub port: u16,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            cloud: false,
            allowed_hosts: Vec::new(),
            cors_origins: Vec::new(),
            client_token: String::new(),
            cookie_secure: false,
            manage_device: false,
            admin_password: String::new(),
            hass_url: String::new(),
            hass_token: String::new(),
            hotspot_ip: IpAddr::from([10, 42, 0, 1]),
            bcrypt_cost: 10,
            version: env!("CARGO_PKG_VERSION").into(),
            direkt: true,
            port: 80,
        }
    }
}

impl Config {
    pub fn from_env() -> Self {
        let get = |name: &str| std::env::var(name).unwrap_or_default().trim().to_string();
        let flag = |name: &str| matches!(get(name).to_ascii_lowercase().as_str(), "1" | "true" | "yes");
        let list = |name: &str| -> Vec<String> {
            get(name).split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
        };
        let cloud = get("DEPLOYMENT_MODE") == "cloud";
        let mut cors_origins = list("CORS_ALLOWED_ORIGINS");
        if !cors_origins.is_empty() && (!cloud || cors_origins.iter().any(|o| o == "*")) {
            log::warn!("CORS_ALLOWED_ORIGINS wird ignoriert (lokaler Betrieb oder \"*\")");
            cors_origins.clear();
        }
        Config {
            cloud,
            allowed_hosts: list("EINK_ALLOWED_HOSTS"),
            cors_origins,
            client_token: get("EINK_CLIENT_TOKEN"),
            cookie_secure: flag("EINK_COOKIE_SECURE"),
            manage_device: flag("EINK_MANAGE_DEVICE"),
            admin_password: std::env::var("EINK_ADMIN_PASSWORD").unwrap_or_default(),
            hass_url: get("EINK_HASS_URL"),
            hass_token: get("EINK_HASS_TOKEN"),
            direkt: get("EINK_DIREKT") != "0",
            ..Config::default()
        }
    }
}
