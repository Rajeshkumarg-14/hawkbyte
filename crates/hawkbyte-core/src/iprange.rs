//! Offline IP -> ASN / country lookup from a user-supplied `ip2asn-combined.tsv` style file.
//!
//! Format (tab separated): `range_start  range_end  AS_number  country_code  AS_description`.
//! The app never downloads this file; the user places it in the data folder. Input is untrusted:
//! file size, line length and row count are capped, and bad rows are skipped and counted.

use std::io::BufRead;
use std::net::IpAddr;
use std::path::Path;

use crate::error::{CoreError, Result};

pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_LINE_BYTES: usize = 4096;
pub const MAX_ROWS: usize = 3_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeoInfo {
    pub asn: u32,
    pub country: String,
    pub org: String,
}

#[derive(Debug, Clone)]
struct Entry {
    start: u128,
    end: u128,
    info: GeoInfo,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LoadStats {
    pub rows: usize,
    pub skipped: usize,
}

#[derive(Debug, Default)]
pub struct GeoDb {
    v4: Vec<Entry>,
    v6: Vec<Entry>,
}

fn key(ip: &IpAddr) -> u128 {
    match ip {
        IpAddr::V4(v) => u128::from(u32::from(*v)),
        IpAddr::V6(v) => u128::from(*v),
    }
}

impl GeoDb {
    pub fn len(&self) -> usize {
        self.v4.len() + self.v6.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Parse from any reader. Rows with AS 0 ("not routed") and malformed rows are skipped.
    pub fn from_reader<R: BufRead>(mut r: R) -> Result<(Self, LoadStats)> {
        let mut db = GeoDb::default();
        let mut stats = LoadStats::default();
        let mut total: u64 = 0;
        let mut line = Vec::with_capacity(256);
        loop {
            line.clear();
            // Read at most MAX_LINE_BYTES + 1 so a newline-free file cannot exhaust memory.
            let n = read_line_limited(&mut r, &mut line, MAX_LINE_BYTES + 1)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > MAX_FILE_BYTES {
                return Err(CoreError::Geo("file is larger than the 256 MB limit"));
            }
            if line.len() > MAX_LINE_BYTES && !line.ends_with(b"\n") {
                stats.skipped += 1;
                skip_rest_of_line(&mut r)?;
                continue;
            }
            let Ok(text) = std::str::from_utf8(&line) else {
                stats.skipped += 1;
                continue;
            };
            let text = text.trim_end_matches(['\r', '\n']);
            if text.is_empty() || text.starts_with('#') {
                continue;
            }
            match parse_row(text) {
                Some((v6, e)) => {
                    if db.len() >= MAX_ROWS {
                        return Err(CoreError::Geo("too many rows"));
                    }
                    if v6 {
                        db.v6.push(e);
                    } else {
                        db.v4.push(e);
                    }
                    stats.rows += 1;
                }
                None => stats.skipped += 1,
            }
        }
        db.v4.sort_by_key(|e| e.start);
        db.v6.sort_by_key(|e| e.start);
        Ok((db, stats))
    }

    pub fn load(path: &Path) -> Result<(Self, LoadStats)> {
        let meta = std::fs::metadata(path).map_err(|e| CoreError::Io(e.kind().to_string()))?;
        if meta.len() > MAX_FILE_BYTES {
            return Err(CoreError::Geo("file is larger than the 256 MB limit"));
        }
        let f = std::fs::File::open(path).map_err(|e| CoreError::Io(e.kind().to_string()))?;
        Self::from_reader(std::io::BufReader::new(f))
    }

    pub fn lookup(&self, ip: &IpAddr) -> Option<&GeoInfo> {
        let list = if ip.is_ipv4() { &self.v4 } else { &self.v6 };
        let k = key(ip);
        let idx = list.partition_point(|e| e.start <= k);
        let e = list.get(idx.checked_sub(1)?)?;
        (k <= e.end).then_some(&e.info)
    }
}

fn read_line_limited<R: BufRead>(r: &mut R, out: &mut Vec<u8>, limit: usize) -> Result<usize> {
    let mut read = 0;
    loop {
        let buf = r
            .fill_buf()
            .map_err(|e| CoreError::Io(e.kind().to_string()))?;
        if buf.is_empty() {
            return Ok(read);
        }
        let room = limit.saturating_sub(read);
        if room == 0 {
            return Ok(read);
        }
        let take = buf.len().min(room);
        match buf[..take].iter().position(|b| *b == b'\n') {
            Some(p) => {
                out.extend_from_slice(&buf[..=p]);
                r.consume(p + 1);
                return Ok(read + p + 1);
            }
            None => {
                out.extend_from_slice(&buf[..take]);
                r.consume(take);
                read += take;
            }
        }
    }
}

fn skip_rest_of_line<R: BufRead>(r: &mut R) -> Result<()> {
    loop {
        let buf = r
            .fill_buf()
            .map_err(|e| CoreError::Io(e.kind().to_string()))?;
        if buf.is_empty() {
            return Ok(());
        }
        match buf.iter().position(|b| *b == b'\n') {
            Some(p) => {
                r.consume(p + 1);
                return Ok(());
            }
            None => {
                let n = buf.len();
                r.consume(n);
            }
        }
    }
}

fn parse_row(line: &str) -> Option<(bool, Entry)> {
    let mut it = line.splitn(5, '\t');
    let start: IpAddr = it.next()?.trim().parse().ok()?;
    let end: IpAddr = it.next()?.trim().parse().ok()?;
    let asn: u32 = it.next()?.trim().parse().ok()?;
    let country = it.next()?.trim();
    let org = it.next().unwrap_or("").trim();
    if asn == 0 || start.is_ipv4() != end.is_ipv4() {
        return None;
    }
    let (s, e) = (key(&start), key(&end));
    if s > e {
        return None;
    }
    let country = if country.len() == 2 && country.bytes().all(|b| b.is_ascii_alphabetic()) {
        country.to_ascii_uppercase()
    } else {
        String::from("ZZ")
    };
    let org: String = org.chars().filter(|c| !c.is_control()).take(120).collect();
    Some((
        start.is_ipv6(),
        Entry {
            start: s,
            end: e,
            info: GeoInfo { asn, country, org },
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const SAMPLE: &str = "\
# comment line
1.0.0.0\t1.0.0.255\t13335\tUS\tCLOUDFLARENET
1.0.1.0\t1.0.3.255\t0\tNone\tNot routed
8.8.8.0\t8.8.8.255\t15169\tUS\tGOOGLE
49.204.0.0\t49.207.255.255\t24186\tIN\tRAILTEL-AS-AP
2606:4700::\t2606:4700:ffff:ffff:ffff:ffff:ffff:ffff\t13335\tUS\tCLOUDFLARENET
";

    fn db() -> GeoDb {
        GeoDb::from_reader(Cursor::new(SAMPLE)).unwrap().0
    }

    #[test]
    fn looks_up_v4_and_v6() {
        let d = db();
        let g = d.lookup(&"8.8.8.8".parse().unwrap()).unwrap();
        assert_eq!(
            (g.asn, g.country.as_str(), g.org.as_str()),
            (15169, "US", "GOOGLE")
        );
        assert_eq!(
            d.lookup(&"49.205.1.1".parse().unwrap()).unwrap().country,
            "IN"
        );
        assert_eq!(
            d.lookup(&"2606:4700:7::da".parse().unwrap()).unwrap().asn,
            13335
        );
    }

    #[test]
    fn range_edges_are_inclusive() {
        let d = db();
        assert!(d.lookup(&"8.8.8.0".parse().unwrap()).is_some());
        assert!(d.lookup(&"8.8.8.255".parse().unwrap()).is_some());
        assert!(d.lookup(&"8.8.7.255".parse().unwrap()).is_none());
        assert!(d.lookup(&"8.8.9.0".parse().unwrap()).is_none());
    }

    #[test]
    fn unrouted_rows_and_gaps_return_none() {
        let d = db();
        assert!(
            d.lookup(&"1.0.2.1".parse().unwrap()).is_none(),
            "AS 0 rows are skipped"
        );
        assert!(d.lookup(&"200.1.1.1".parse().unwrap()).is_none());
        assert!(d.lookup(&"0.0.0.0".parse().unwrap()).is_none());
        assert!(d.lookup(&"255.255.255.255".parse().unwrap()).is_none());
        assert!(d.lookup(&"::1".parse().unwrap()).is_none());
    }

    #[test]
    fn stats_count_rows_and_skips() {
        let (d, st) = GeoDb::from_reader(Cursor::new(SAMPLE)).unwrap();
        assert_eq!(d.len(), 4);
        assert_eq!(st.rows, 4);
        assert_eq!(st.skipped, 1);
    }

    #[test]
    fn malformed_rows_are_skipped_not_fatal() {
        let bad = "not an ip\t1.1.1.1\t5\tUS\tX\n1.1.1.1\t1.1.1.0\t5\tUS\tReversed\n1.1.1.1\t1.1.1.1\tabc\tUS\tX\n\
                   1.1.1.1\t::1\t5\tUS\tMixed\n9.9.9.9\t9.9.9.9\t19281\tUS\tQUAD9\n";
        let (d, st) = GeoDb::from_reader(Cursor::new(bad)).unwrap();
        assert_eq!(st.skipped, 4);
        assert_eq!(d.len(), 1);
        assert_eq!(d.lookup(&"9.9.9.9".parse().unwrap()).unwrap().org, "QUAD9");
    }

    #[test]
    fn hostile_text_is_sanitised() {
        let s = format!(
            "5.5.5.5\t5.5.5.5\t7\tus\t{}\u{7}\u{1b}[31mEVIL\n",
            "A".repeat(500)
        );
        let (d, _) = GeoDb::from_reader(Cursor::new(s)).unwrap();
        let g = d.lookup(&"5.5.5.5".parse().unwrap()).unwrap();
        assert_eq!(g.country, "US");
        assert!(g.org.chars().count() <= 120);
        assert!(!g.org.chars().any(char::is_control));
    }

    #[test]
    fn bad_country_becomes_zz() {
        let (d, _) = GeoDb::from_reader(Cursor::new("6.6.6.6\t6.6.6.6\t9\tNone\tX\n")).unwrap();
        assert_eq!(d.lookup(&"6.6.6.6".parse().unwrap()).unwrap().country, "ZZ");
    }

    #[test]
    fn overlong_lines_are_skipped_without_blowing_up() {
        let mut s = String::from("7.7.7.7\t7.7.7.7\t1\tUS\t");
        s.push_str(&"x".repeat(MAX_LINE_BYTES * 3));
        s.push('\n');
        s.push_str("8.8.4.4\t8.8.4.4\t15169\tUS\tGOOGLE\n");
        let (d, st) = GeoDb::from_reader(Cursor::new(s)).unwrap();
        assert_eq!(st.skipped, 1);
        assert_eq!(d.len(), 1);
        assert!(d.lookup(&"8.8.4.4".parse().unwrap()).is_some());
    }

    #[test]
    fn invalid_utf8_row_is_skipped() {
        let mut bytes = b"1.2.3.4\t1.2.3.4\t5\tUS\t".to_vec();
        bytes.extend_from_slice(&[0xff, 0xfe, b'\n']);
        bytes.extend_from_slice(b"9.9.9.9\t9.9.9.9\t19281\tUS\tQUAD9\n");
        let (d, st) = GeoDb::from_reader(Cursor::new(bytes)).unwrap();
        assert_eq!((d.len(), st.skipped), (1, 1));
    }

    #[test]
    fn empty_input_is_an_empty_db() {
        let (d, st) = GeoDb::from_reader(Cursor::new("")).unwrap();
        assert!(d.is_empty());
        assert_eq!((st.rows, st.skipped), (0, 0));
        assert!(d.lookup(&"1.1.1.1".parse().unwrap()).is_none());
    }

    #[test]
    fn missing_file_is_a_clean_error() {
        let r = GeoDb::load(Path::new("definitely-not-here.tsv"));
        assert!(matches!(r, Err(CoreError::Io(_))));
    }

    #[test]
    fn unsorted_input_still_looks_up_correctly() {
        let s = "9.9.9.0\t9.9.9.255\t19281\tUS\tQUAD9\n1.1.1.0\t1.1.1.255\t13335\tUS\tCF\n";
        let (d, _) = GeoDb::from_reader(Cursor::new(s)).unwrap();
        assert_eq!(d.lookup(&"1.1.1.1".parse().unwrap()).unwrap().asn, 13335);
        assert_eq!(d.lookup(&"9.9.9.9".parse().unwrap()).unwrap().asn, 19281);
    }
}
