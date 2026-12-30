/// Formatting and small name helpers shared by the UI and the workers.

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_duration(seconds: u64) -> String {
    if seconds < 60 {
        "< 1 phút".into()
    } else if seconds < 3600 {
        format!("{} phút", seconds / 60)
    } else {
        let hours = seconds / 3600;
        let minutes = (seconds % 3600) / 60;
        if minutes == 0 {
            format!("{hours} giờ")
        } else {
            format!("{hours} giờ {minutes} phút")
        }
    }
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// UTC date as YYYY-MM-DD.
pub fn format_date(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// UTC date and time as YYYY-MM-DD HH:MM.
pub fn format_datetime(unix_secs: u64) -> String {
    let time = unix_secs % 86_400;
    format!(
        "{} {:02}:{:02} UTC",
        format_date(unix_secs),
        time / 3600,
        (time % 3600) / 60
    )
}

/// A conservative folder id from a display name. Vietnamese letters fold to ASCII;
/// other non-ASCII letters are dropped, so callers should fall back to "instance" when empty.
pub fn slugify(name: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        let lower = c.to_lowercase().next().unwrap_or(c);
        let folded = match lower {
            'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
            | 'ặ' | 'ẳ' | 'ẵ' => Some('a'),
            'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' => {
                Some('e')
            }
            'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' => Some('i'),
            'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
            | 'ợ' | 'ở' | 'ỡ' => Some('o'),
            'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' => {
                Some('u')
            }
            'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' => Some('y'),
            'đ' => Some('d'),
            _ => lower.is_ascii_alphanumeric().then_some(lower),
        };
        if let Some(ch) = folded {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(ch);
            if out.len() >= max_len {
                break;
            }
        } else {
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

pub fn unique_instance_id(name: &str, taken: &[String]) -> String {
    let base = {
        let s = slugify(name, 24);
        if s.is_empty() {
            "instance".to_string()
        } else {
            s
        }
    };
    if !taken.iter().any(|t| t == &base) && base != "default" {
        return base;
    }
    for n in 2..10_000 {
        let candidate = format!("{base}-{n}");
        if !taken.iter().any(|t| t == &candidate) {
            return candidate;
        }
    }
    format!("{base}-{}", crate::models::now_unix())
}

pub fn short(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| !w.is_empty()).collect();
    match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect::<String>().to_uppercase(),
        [first, second, ..] => {
            let a = first.chars().next().unwrap_or('?');
            let b = second.chars().next().unwrap_or('?');
            format!("{a}{b}").to_uppercase()
        }
    }
}

/// Splits extra game arguments like a shell would: whitespace separates words,
/// single/double quotes group, and a backslash escapes inside double quotes.
pub fn split_args(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has_word = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    // Only quote, backslash and whitespace are escaped; Windows paths stay intact.
                    if matches!(chars.peek(), Some('"') | Some('\\'))
                        || chars.peek().is_some_and(|n| n.is_whitespace())
                    {
                        if let Some(next) = chars.next() {
                            cur.push(next);
                        }
                    } else {
                        cur.push('\\');
                    }
                } else {
                    cur.push(c);
                }
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    has_word = true;
                }
                '\\' => {
                    has_word = true;
                    if matches!(chars.peek(), Some('"') | Some('\'') | Some('\\'))
                        || chars.peek().is_some_and(|n| n.is_whitespace())
                    {
                        if let Some(next) = chars.next() {
                            cur.push(next);
                        }
                    } else {
                        cur.push('\\');
                    }
                }
                c if c.is_whitespace() => {
                    if has_word {
                        args.push(std::mem::take(&mut cur));
                        has_word = false;
                    }
                }
                c => {
                    cur.push(c);
                    has_word = true;
                }
            },
        }
    }
    if has_word {
        args.push(cur);
    }
    args
}

/// Accepts `host` or `host:port` for Quick Play multiplayer.
pub fn valid_server_address(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.len() > 260 {
        return false;
    }
    let (host, port) = match text.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (text, None),
    };
    if host.is_empty()
        || host.len() > 253
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
    {
        return false;
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return false;
    }
    match port {
        None => true,
        Some(port) => {
            !port.is_empty()
                && port.len() <= 5
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|p| p > 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "2 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3.00 GB");
    }

    #[test]
    fn formats_dates() {
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(1_798_502_400), "2026-12-29");
        assert!(format_datetime(0).starts_with("1970-01-01 00:00"));
    }

    #[test]
    fn slugifies_names() {
        assert_eq!(slugify("My Cool Pack!", 24), "my-cool-pack");
        assert_eq!(slugify("  ---  ", 24), "");
        assert_eq!(slugify("a--b", 24), "a-b");
        assert_eq!(slugify("Khác Đặc Biệt!", 24), "khac-dac-biet");
    }

    #[test]
    fn unique_ids_skip_taken_and_default() {
        let taken = vec!["default".to_string(), "pack".to_string()];
        assert_eq!(unique_instance_id("Pack", &taken), "pack-2");
        assert_eq!(unique_instance_id("Khác", &taken), "khac");
        assert_eq!(unique_instance_id("中文", &taken), "instance");
        assert_eq!(
            unique_instance_id("Khác", &["instance".into()]),
            "instance-2"
        );
    }

    #[test]
    fn splits_extra_arguments() {
        assert_eq!(
            split_args(r#"--server-thread 4 --name "An Vui" --x 'a b'"#),
            vec!["--server-thread", "4", "--name", "An Vui", "--x", "a b"]
        );
        assert_eq!(split_args("  "), Vec::<String>::new());
        assert_eq!(
            split_args(r#"--p "C:\Games\Hz""#),
            vec!["--p", r"C:\Games\Hz"]
        );
        assert_eq!(
            split_args(r"--p C:\Games\Hz --q a\ b"),
            vec!["--p", r"C:\Games\Hz", "--q", "a b"]
        );
    }

    #[test]
    fn server_addresses_are_host_or_host_port() {
        assert!(valid_server_address("play.example.org"));
        assert!(valid_server_address("localhost:25565"));
        assert!(valid_server_address("my_server.ely.by:1"));
        assert!(!valid_server_address(""));
        assert!(!valid_server_address("host/path"));
        assert!(!valid_server_address("host name"));
        assert!(!valid_server_address("host:0"));
        assert!(!valid_server_address("host:65536"));
        assert!(!valid_server_address("host:"));
        assert!(!valid_server_address(":25565"));
        assert!(!valid_server_address("a..b"));
        assert!(!valid_server_address("user@host"));
        assert!(!valid_server_address("host:abc"));
    }
}
