//! CSV and JSON export. Text fields are neutralised against spreadsheet formula injection
//! (a process or network name starting with `=`, `+`, `-` or `@` must not run as a formula).

use serde::Serialize;

use crate::error::{CoreError, Result};
use crate::model::AppNetworkUsage;

/// Escape one text field for CSV and defuse spreadsheet formulas.
pub fn csv_field(s: &str) -> String {
    let mut v = String::with_capacity(s.len() + 2);
    if matches!(s.chars().next(), Some('=' | '+' | '-' | '@' | '\t' | '\r')) {
        v.push('\'');
    }
    v.push_str(s);
    if v.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v
    }
}

/// CSV of the app x network matrix. Numbers are written as plain integers.
pub fn matrix_csv(rows: &[AppNetworkUsage]) -> String {
    let mut out = String::from("app,network,sent_bytes,received_bytes\r\n");
    for r in rows {
        out.push_str(&format!(
            "{},{},{},{}\r\n",
            csv_field(&r.app_name),
            csv_field(&r.network_name),
            r.tx,
            r.rx
        ));
    }
    out
}

pub fn to_json<T: Serialize + ?Sized>(value: &T) -> Result<String> {
    serde_json::to_string_pretty(value)
        .map_err(|_| CoreError::Invalid("could not serialise export"))
}

/// File name chosen by the backend (never taken from the UI): `hawkbyte-YYYYMMDD-HHMM.<ext>`.
pub fn file_name(now_ts: i64, ext: &str) -> Result<String> {
    if !matches!(ext, "csv" | "json") {
        return Err(CoreError::Invalid("unsupported export type"));
    }
    let days = now_ts.div_euclid(86_400);
    let secs = now_ts.rem_euclid(86_400);
    let (y, m, d) = crate::timeutil::civil_from_days(days);
    Ok(format!(
        "hawkbyte-{y:04}{m:02}{d:02}-{:02}{:02}.{ext}",
        secs / 3600,
        (secs % 3600) / 60
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(app: &str, net: &str, tx: i64, rx: i64) -> AppNetworkUsage {
        AppNetworkUsage {
            app_id: 1,
            app_name: app.into(),
            network_id: 1,
            network_name: net.into(),
            tx,
            rx,
        }
    }

    #[test]
    fn plain_fields_unchanged() {
        assert_eq!(csv_field("chrome.exe"), "chrome.exe");
        assert_eq!(csv_field(""), "");
    }

    #[test]
    fn quotes_commas_and_newlines_are_escaped() {
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("line1\nline2"), "\"line1\nline2\"");
    }

    #[test]
    fn formula_injection_is_defused() {
        for evil in [
            "=1+1",
            "+cmd|' /C calc'!A0",
            "-2+3",
            "@SUM(A1)",
            "\tcmd",
            "\rcmd",
        ] {
            let f = csv_field(evil);
            assert!(
                f.starts_with('\'') || f.starts_with("\"'"),
                "{evil:?} -> {f:?}"
            );
        }
        assert_eq!(
            csv_field("=HYPERLINK(\"http://x\",\"y\")"),
            "\"'=HYPERLINK(\"\"http://x\"\",\"\"y\"\")\""
        );
    }

    #[test]
    fn matrix_csv_has_header_rows_and_crlf() {
        let csv = matrix_csv(&[
            row("chrome.exe", "RK hotspot", 10, 20),
            row("=evil", "Home, WiFi", 1, 2),
        ]);
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert_eq!(lines[0], "app,network,sent_bytes,received_bytes");
        assert_eq!(lines[1], "chrome.exe,RK hotspot,10,20");
        assert_eq!(lines[2], "'=evil,\"Home, WiFi\",1,2");
        assert_eq!(lines[3], "");
    }

    #[test]
    fn empty_matrix_is_header_only() {
        assert_eq!(matrix_csv(&[]), "app,network,sent_bytes,received_bytes\r\n");
    }

    #[test]
    fn json_roundtrips() {
        let j = to_json(&[row("a", "n", 1, 2)]).unwrap();
        assert!(j.contains("\"app_name\": \"a\""));
        assert!(j.contains("\"rx\": 2"));
    }

    #[test]
    fn file_name_is_backend_controlled() {
        // 2026-12-10 16:05 UTC
        let ts = crate::timeutil::days_from_civil(2026, 12, 10) * 86_400 + 16 * 3600 + 5 * 60;
        assert_eq!(file_name(ts, "csv").unwrap(), "hawkbyte-20261210-1605.csv");
        assert_eq!(
            file_name(ts, "json").unwrap(),
            "hawkbyte-20261210-1605.json"
        );
        assert!(file_name(ts, "exe").is_err());
        assert!(file_name(ts, "../x").is_err());
    }
}
