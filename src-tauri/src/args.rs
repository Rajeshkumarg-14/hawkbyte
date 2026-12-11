//! Command line of the app. The only flag is `--startup`, used by the Windows autostart entry.

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Args {
    /// Started at sign-in: stay in the tray, no window, wait before sampling.
    pub startup: bool,
}

pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut out = Args::default();
    for a in args {
        match a.as_str() {
            "--startup" => out.startup = true,
            _ => {
                return Err(format!(
                    "unknown argument: {}",
                    a.chars().take(40).collect::<String>()
                ))
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Result<Args, String> {
        parse(v.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn no_args_is_a_normal_launch() {
        assert_eq!(p(&[]), Ok(Args { startup: false }));
    }

    #[test]
    fn startup_flag() {
        assert_eq!(p(&["--startup"]), Ok(Args { startup: true }));
        assert_eq!(p(&["--startup", "--startup"]), Ok(Args { startup: true }));
    }

    #[test]
    fn anything_else_is_rejected() {
        assert!(p(&["--elevate"]).is_err());
        assert!(p(&["--startup", "x"]).is_err());
        assert!(p(&["-startup"]).is_err());
        assert!(p(&[""]).is_err());
    }

    #[test]
    fn error_text_is_bounded() {
        let long = "x".repeat(500);
        let e = p(&[long.as_str()]).unwrap_err();
        assert!(e.len() < 80);
    }
}
