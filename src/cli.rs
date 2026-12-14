use crate::discovery::DISCOVERY_PORT;
use crate::protocol::{DEFAULT_DEBUG_UDP_PORT, DEFAULT_UDP_PORT};
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct CliOptions {
    pub target: String,
    pub audio_port: u16,
    pub debug_port: u16,
    pub discovery_port: u16,
    pub discovery_enabled: bool,
    pub start_emitter: bool,
    pub start_receiver: bool,
    pub continuous: bool,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            target: "127.0.0.1".into(),
            audio_port: DEFAULT_UDP_PORT,
            debug_port: DEFAULT_DEBUG_UDP_PORT,
            discovery_port: DISCOVERY_PORT,
            discovery_enabled: true,
            start_emitter: false,
            start_receiver: false,
            continuous: false,
        }
    }
}

pub enum ParseResult {
    Run(CliOptions),
    Help,
    Version,
}

static OPTIONS: OnceLock<CliOptions> = OnceLock::new();

pub fn current() -> &'static CliOptions {
    OPTIONS.get_or_init(CliOptions::default)
}

pub fn install(options: CliOptions) {
    let _ = OPTIONS.set(options);
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<ParseResult, String> {
    let args: Vec<String> = args.into_iter().collect();
    let mut options = CliOptions::default();
    let mut index = 1;

    while index < args.len() {
        let argument = &args[index];
        let (flag, inline_value) = match argument.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_string())),
            None => (argument.as_str(), None),
        };
        match flag {
            "-h" | "--help" => return Ok(ParseResult::Help),
            "-v" | "-V" | "--version" => return Ok(ParseResult::Version),
            "-t" | "--target" => {
                options.target = required_value(&args, &mut index, flag, inline_value)?;
                if options.target.trim().is_empty() {
                    return Err("La cible ne peut pas être vide.".into());
                }
            }
            "-p" | "--port" | "--audio-port" => {
                options.audio_port = parse_port(
                    &required_value(&args, &mut index, flag, inline_value)?,
                    flag,
                )?;
            }
            "--debug-port" => {
                options.debug_port = parse_port(
                    &required_value(&args, &mut index, flag, inline_value)?,
                    flag,
                )?;
            }
            "--discovery-port" => {
                options.discovery_port = parse_port(
                    &required_value(&args, &mut index, flag, inline_value)?,
                    flag,
                )?;
            }
            "--no-discovery" if inline_value.is_none() => options.discovery_enabled = false,
            "--start-emitter" if inline_value.is_none() => options.start_emitter = true,
            "--start-receiver" if inline_value.is_none() => options.start_receiver = true,
            "--continuous" if inline_value.is_none() => options.continuous = true,
            _ => return Err(format!("Option inconnue ou valeur inattendue : {argument}")),
        }
        index += 1;
    }

    if options.audio_port == options.debug_port {
        return Err("Le port audio et le port diagnostic doivent être différents.".into());
    }
    if options.discovery_enabled
        && (options.discovery_port == options.audio_port
            || options.discovery_port == options.debug_port)
    {
        return Err(
            "Le port de découverte doit être distinct des ports audio et diagnostic.".into(),
        );
    }

    Ok(ParseResult::Run(options))
}

fn required_value(
    args: &[String],
    index: &mut usize,
    flag: &str,
    inline_value: Option<String>,
) -> Result<String, String> {
    if let Some(value) = inline_value {
        return Ok(value);
    }
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("Valeur manquante après {flag}."))
}

fn parse_port(value: &str, flag: &str) -> Result<u16, String> {
    let port = value
        .parse::<u16>()
        .map_err(|_| format!("Port invalide pour {flag} : {value}"))?;
    if port < 1024 {
        return Err(format!(
            "Le port de {flag} doit être compris entre 1024 et 65535."
        ));
    }
    Ok(port)
}

pub fn help_text() -> String {
    format!(
        concat!(
        "Usage: mic-wifi [OPTIONS]\n\n",
        "Options:\n",
        "  -h, --help                    Affiche cette aide et quitte\n",
        "  -v, -V, --version             Affiche la version et quitte\n",
        "  -t, --target <HOTE>           Cible audio (IP, IPv6 ou nom DNS) [défaut: 127.0.0.1]\n",
        "  -p, --port, --audio-port <N>  Port audio UDP [défaut: {}]\n",
        "      --debug-port <N>          Port diagnostic UDP [défaut: {}]\n",
        "      --discovery-port <N>      Port de découverte [défaut: {}]\n",
        "      --no-discovery           Désactive la découverte automatique\n",
        "      --start-emitter          Démarre le micro au lancement\n",
        "      --start-receiver         Démarre le récepteur au lancement\n",
        "      --continuous             Démarre l'émetteur en mode continu (sans PTT)\n\n",
        "Exemple: mic-wifi --target 192.168.1.25 --start-emitter"
    ),
        DEFAULT_UDP_PORT, DEFAULT_DEBUG_UDP_PORT, DISCOVERY_PORT
    )
}
