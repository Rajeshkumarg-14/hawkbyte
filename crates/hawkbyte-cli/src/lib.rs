//! The parts of the command-line tool that need no operating system: parsing, formatting and
//! checking the release information downloaded by `update`.

pub const HELP: &str = "\
Hawkbyte command-line helpers
By Rajesh Kumar G | https://rajeshkumarg.com | https://github.com/Rajeshkumarg-14

Usage: hawkbyte <command>

Commands:
  help                  Show this help
  version               Show the version
  doctor                Check that Hawkbyte is installed and working
  status                Today's data use and the current network
  top [days]            Apps that used the most data (default: 1 day, up to 90)
  startup [on|off]      Show or change \"start with Windows\"
  update                Check whether a newer version exists (contacts the Hawkbyte website)
  open                  Open the Hawkbyte window

Only `update` uses the network. Nothing is downloaded or installed automatically.
";

/// Who made it, shown with the version.
pub const CREDIT: &str =
    "By Rajesh Kumar G | https://rajeshkumarg.com | https://github.com/Rajeshkumarg-14";

/// Longest history `top` will add up.
pub const MAX_DAYS: u32 = 90;

/// Where releases must come from. Anything else in the downloaded file is rejected.
pub const DOWNLOAD_PREFIX: &str = "https://github.com/Rajeshkumarg-14/hawkbyte/releases/download/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Doctor,
    Status,
    Top(u32),
    Startup(Option<bool>),
    Update,
    Open,
}

pub fn parse(args: &[String]) -> Result<Command, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let shown = |w: &str| w.chars().take(40).collect::<String>();
    Ok(match words.as_slice() {
        [] | ["help" | "--help" | "-h" | "/?"] => Command::Help,
        ["version" | "--version" | "-V"] => Command::Version,
        ["doctor"] => Command::Doctor,
        ["status"] => Command::Status,
        ["top"] => Command::Top(1),
        ["top", n] => match n.parse::<u32>() {
            Ok(d) if (1..=MAX_DAYS).contains(&d) => Command::Top(d),
            _ => return Err(format!("days must be a number from 1 to {MAX_DAYS}")),
        },
        ["startup"] => Command::Startup(None),
        ["startup", "on"] => Command::Startup(Some(true)),
        ["startup", "off"] => Command::Startup(Some(false)),
        ["update"] => Command::Update,
        ["open"] => Command::Open,
        [first, ..] => return Err(format!("unknown command: {}", shown(first))),
    })
}

/// Bytes as a short human figure (1 KB = 1024 bytes, as in the app).
pub fn format_bytes(n: i64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let n = n.max(0);
    if n < 1024 {
        return format!("{n} B");
    }
    #[allow(clippy::cast_precision_loss)]
    let mut v = n as f64;
    let mut unit = "B";
    for u in UNITS {
        if v < 1024.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    format!("{v:.1} {unit}")
}

/// `major.minor.patch` as numbers, or `None` for anything else.
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let mut parts = s.split('.');
    let mut next = || {
        parts
            .next()
            .filter(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse::<u32>().ok())
    };
    let v = (next()?, next()?, next()?);
    parts.next().is_none().then_some(v)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
}

/// Read the website's `release.json`. Every field is checked before it is shown to the user.
pub fn parse_release(json: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json)
        .map_err(|_| "the release information is not valid".to_owned())?;
    let field = |k: &str| v.get(k).and_then(serde_json::Value::as_str).unwrap_or("");
    if field("status") != "released" {
        return Err("no release has been published".to_owned());
    }
    let (version, url, sha256) = (field("version"), field("url"), field("sha256"));
    let url_ok = url.starts_with(DOWNLOAD_PREFIX)
        && url.len() < 300
        && url.bytes().all(|b| b.is_ascii_graphic());
    let sha_ok = sha256.len() == 64
        && sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if parse_version(version).is_none() || !url_ok || !sha_ok {
        return Err("the release information failed its checks".to_owned());
    }
    Ok(Release {
        version: version.to_owned(),
        url: url.to_owned(),
        sha256: sha256.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Result<Command, String> {
        parse(&v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn commands_parse() {
        assert_eq!(p(&[]), Ok(Command::Help));
        assert_eq!(p(&["--help"]), Ok(Command::Help));
        assert_eq!(p(&["doctor"]), Ok(Command::Doctor));
        assert_eq!(p(&["top"]), Ok(Command::Top(1)));
        assert_eq!(p(&["top", "7"]), Ok(Command::Top(7)));
        assert_eq!(p(&["startup", "off"]), Ok(Command::Startup(Some(false))));
        assert!(p(&["top", "0"]).is_err());
        assert!(p(&["top", "91"]).is_err());
        assert!(p(&["top", "x"]).is_err());
        assert!(p(&["startup", "maybe"]).is_err());
        assert!(p(&["nonsense"]).is_err());
    }

    #[test]
    fn bytes_are_readable() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(-5), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(parse_version("1.2.x"), None);
    }

    #[test]
    fn release_information_is_checked() {
        let sha = "a".repeat(64);
        let ok = format!(
            r#"{{"status":"released","version":"0.2.0","url":"{DOWNLOAD_PREFIX}v0.2.0/x.exe","sha256":"{sha}"}}"#
        );
        assert_eq!(
            parse_release(&ok).map(|r| r.version),
            Ok("0.2.0".to_owned())
        );
        assert!(parse_release("not json").is_err());
        assert!(parse_release(r#"{"status":"none"}"#).is_err());
        assert!(parse_release(&ok.replace("github.com/Rajeshkumarg-14", "evil.example")).is_err());
        assert!(parse_release(&ok.replace(&sha, "abc")).is_err());
    }
}
