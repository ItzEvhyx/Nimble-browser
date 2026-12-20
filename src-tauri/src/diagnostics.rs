use std::io::Write;
use std::panic::PanicHookInfo;

const MAX_DIAGNOSTIC_CHARS: usize = 4096;

const REDACTED_URL: &str = "[redacted-url]";
const REDACTED_TOKEN: &str = "[redacted-token]";
const REDACTED_COOKIE: &str = "[redacted-cookie]";
const REDACTED_CREDENTIAL: &str = "[redacted-credential]";

const SENSITIVE_CREDENTIAL_KEYS: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "passphrase",
    "secret",
    "client_secret",
    "api_secret",
    "vault_key",
    "master_key",
    "private_key",
    "signing_key",
    "credential",
    "credentials",
];

const SENSITIVE_TOKEN_KEYS: &[&str] = &[
    "token",
    "access_token",
    "refresh_token",
    "id_token",
    "auth_token",
    "api_token",
    "csrf_token",
    "xsrf_token",
    "xsrf-token",
    "session_token",
    "oauth_token",
    "api_key",
    "apikey",
    "x-api-key",
    "x-auth-token",
    "x-csrf-token",
    "x-xsrf-token",
    "x-session-token",
    "x-amz-signature",
    "x-amz-security-token",
    "x-amz-credential",
    "authorization",
    "proxy-authorization",
];

const SENSITIVE_COOKIE_KEYS: &[&str] = &[
    "cookie",
    "cookies",
    "set-cookie",
    "sessionid",
    "session_id",
    "jsessionid",
    "phpsessid",
    "csrftoken",
    "auth_cookie",
    "sid",
];

/// Redacts URLs, bearer/basic/API tokens, cookies, and credential values from error messages
/// and crash diagnostics while preserving actionable error context (status codes, IO errors,
/// component names).
pub fn redact_diagnostic_text(input: &str) -> String {
    let cleaned = sanitize_control_chars(input);
    let step1 = redact_sensitive_header_lines(&cleaned);
    let step2 = redact_urls(&step1);
    let step3 = redact_auth_schemes(&step2);
    let step4 = redact_sensitive_kv(&step3);
    let step5 = redact_standalone_tokens(&step4);
    truncate_bounded(&step5, MAX_DIAGNOSTIC_CHARS)
}

/// Formats a crash/panic diagnostic message with all URLs, tokens, cookies, and credentials
/// redacted from the panic payload and user-specific absolute source prefixes stripped.
pub fn format_redacted_panic(
    thread_name: &str,
    location: Option<(&str, u32, u32)>,
    payload: &str,
) -> String {
    let safe_thread = redact_diagnostic_text(thread_name);
    let safe_payload = redact_diagnostic_text(payload);
    match location {
        Some((file, line, col)) => {
            let safe_file = sanitize_source_location(file);
            format!(
                "Nimble panic on thread '{safe_thread}' at {safe_file}:{line}:{col}: {safe_payload}"
            )
        }
        None => format!("Nimble panic on thread '{safe_thread}': {safe_payload}"),
    }
}

/// Installs a process-wide panic hook that scrubs URLs, tokens, cookies, and credential data
/// before writing panic diagnostics to `stderr`.
pub fn install_redacting_panic_hook() {
    std::panic::set_hook(Box::new(|info: &PanicHookInfo<'_>| {
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("unnamed");
        let location = info
            .location()
            .map(|loc| (loc.file(), loc.line(), loc.column()));
        let raw_payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "non-string panic payload".to_string()
        };
        let line = format_redacted_panic(thread_name, location, &raw_payload);
        let mut stderr = std::io::stderr();
        let _ = stderr.write_all(line.as_bytes());
        let _ = stderr.write_all(b"\n");
    }));
}

fn sanitize_source_location(file: &str) -> String {
    let normalized = file.replace('\\', "/");
    for marker in ["src-tauri/src/", "src-tauri/tests/", "/src/"] {
        if let Some(idx) = normalized.find(marker) {
            let trimmed = normalized[idx..].trim_start_matches('/');
            return redact_diagnostic_text(trimmed);
        }
    }
    let basename = normalized
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown");
    redact_diagnostic_text(basename)
}

fn sanitize_control_chars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                }
            }
            '\n' | '\t' => out.push(ch),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn truncate_bounded(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push_str("...[truncated]");
    out
}

fn redact_sensitive_header_lines(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for (idx, line) in input.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed_start = line.trim_start();
        let leading_len = line.len() - trimmed_start.len();
        let lower = trimmed_start.to_ascii_lowercase();

        let header_replacement = if lower.starts_with("set-cookie:") {
            Some(("set-cookie:".len(), REDACTED_COOKIE))
        } else if lower.starts_with("cookie:") {
            Some(("cookie:".len(), REDACTED_COOKIE))
        } else if lower.starts_with("authorization:") {
            Some(("authorization:".len(), REDACTED_TOKEN))
        } else if lower.starts_with("proxy-authorization:") {
            Some(("proxy-authorization:".len(), REDACTED_TOKEN))
        } else if lower.starts_with("x-api-key:") {
            Some(("x-api-key:".len(), REDACTED_TOKEN))
        } else if lower.starts_with("x-auth-token:") {
            Some(("x-auth-token:".len(), REDACTED_TOKEN))
        } else if lower.starts_with("x-csrf-token:") {
            Some(("x-csrf-token:".len(), REDACTED_TOKEN))
        } else if lower.starts_with("x-xsrf-token:") {
            Some(("x-xsrf-token:".len(), REDACTED_TOKEN))
        } else {
            None
        };

        if let Some((prefix_len, placeholder)) = header_replacement {
            out.push_str(&line[..leading_len + prefix_len]);
            out.push(' ');
            out.push_str(placeholder);
        } else {
            out.push_str(line);
        }
    }
    out
}

fn is_scheme_start(b: u8) -> bool {
    b.is_ascii_alphabetic()
}

fn is_scheme_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')
}

fn is_url_boundary_before(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(
            b,
            b'(' | b'[' | b'{' | b'<' | b'"' | b'\'' | b'`' | b',' | b';' | b'=' | b':'
        )
}

fn is_url_stop_byte(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'"' | b'\'' | b'`' | b'<' | b'>')
}

fn trim_url_trailing_punct(slice: &str) -> usize {
    let bytes = slice.as_bytes();
    let mut end = bytes.len();
    while end > 0 {
        let last = bytes[end - 1];
        let should_trim = match last {
            b'.' | b',' | b';' | b':' => true,
            b')' => {
                let opens = bytes[..end].iter().filter(|&&c| c == b'(').count();
                let closes = bytes[..end].iter().filter(|&&c| c == b')').count();
                closes > opens
            }
            b']' => {
                let opens = bytes[..end].iter().filter(|&&c| c == b'[').count();
                let closes = bytes[..end].iter().filter(|&&c| c == b']').count();
                closes > opens
            }
            b'}' => {
                let opens = bytes[..end].iter().filter(|&&c| c == b'{').count();
                let closes = bytes[..end].iter().filter(|&&c| c == b'}').count();
                closes > opens
            }
            _ => false,
        };
        if should_trim {
            end -= 1;
        } else {
            break;
        }
    }
    end
}

fn redact_urls(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let at_boundary = i == 0 || is_url_boundary_before(bytes[i - 1]);
        if at_boundary && is_scheme_start(bytes[i]) {
            // Check for `<scheme>://...`
            let mut j = i + 1;
            while j < bytes.len() && j - i < 32 && is_scheme_char(bytes[j]) {
                j += 1;
            }
            if j + 3 <= bytes.len() && &bytes[j..j + 3] == b"://" {
                let mut end = j + 3;
                while end < bytes.len() && !is_url_stop_byte(bytes[end]) {
                    end += 1;
                }
                let trimmed_len = trim_url_trailing_punct(&input[i..end]);
                if trimmed_len > (j - i) + 3 {
                    out.push_str(REDACTED_URL);
                    i += trimmed_len;
                    continue;
                }
            }

            // Check for opaque sensitive URI schemes (`data:`, `blob:`, `mailto:`, `javascript:`)
            // immediately followed by a non-whitespace payload.
            if j < bytes.len() && bytes[j] == b':' {
                let scheme = &input[i..j];
                if (scheme.eq_ignore_ascii_case("data")
                    || scheme.eq_ignore_ascii_case("blob")
                    || scheme.eq_ignore_ascii_case("mailto")
                    || scheme.eq_ignore_ascii_case("javascript"))
                    && j + 1 < bytes.len()
                    && !is_url_stop_byte(bytes[j + 1])
                {
                    let mut end = j + 1;
                    while end < bytes.len() && !is_url_stop_byte(bytes[end]) {
                        end += 1;
                    }
                    let trimmed_len = trim_url_trailing_punct(&input[i..end]);
                    if trimmed_len > (j - i) + 1 {
                        out.push_str(REDACTED_URL);
                        i += trimmed_len;
                        continue;
                    }
                }
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn is_token_value_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=' | b'~' | b':')
}

fn redact_auth_schemes(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let at_word_start =
            i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if at_word_start {
            let matched = if input[i..].len() > 7 && input[i..i + 6].eq_ignore_ascii_case("bearer")
            {
                Some((6usize, REDACTED_TOKEN))
            } else if input[i..].len() > 6 && input[i..i + 5].eq_ignore_ascii_case("basic") {
                Some((5usize, REDACTED_CREDENTIAL))
            } else {
                None
            };

            if let Some((kw_len, placeholder)) = matched {
                let after_kw = i + kw_len;
                if after_kw < bytes.len() && matches!(bytes[after_kw], b' ' | b'\t') {
                    let mut val_start = after_kw;
                    while val_start < bytes.len() && matches!(bytes[val_start], b' ' | b'\t') {
                        val_start += 1;
                    }
                    if val_start < bytes.len()
                        && !input[val_start..].starts_with("[redacted-")
                        && is_token_value_byte(bytes[val_start])
                    {
                        let mut val_end = val_start;
                        while val_end < bytes.len() && is_token_value_byte(bytes[val_end]) {
                            val_end += 1;
                        }
                        if val_end - val_start >= 4 {
                            out.push_str(&input[i..val_start]);
                            out.push_str(placeholder);
                            i = val_end;
                            continue;
                        }
                    }
                }
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn classify_sensitive_key(key_lower: &str) -> Option<&'static str> {
    if SENSITIVE_CREDENTIAL_KEYS.contains(&key_lower) {
        Some(REDACTED_CREDENTIAL)
    } else if SENSITIVE_TOKEN_KEYS.contains(&key_lower) {
        Some(REDACTED_TOKEN)
    } else if SENSITIVE_COOKIE_KEYS.contains(&key_lower) {
        Some(REDACTED_COOKIE)
    } else {
        None
    }
}

fn is_key_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn redact_sensitive_kv(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let at_boundary = i == 0 || !is_key_byte(bytes[i - 1]);
        if at_boundary {
            let (quote_char, key_start) = if matches!(bytes[i], b'"' | b'\'') {
                (Some(bytes[i]), i + 1)
            } else {
                (None, i)
            };

            let mut key_end = key_start;
            while key_end < bytes.len() && is_key_byte(bytes[key_end]) {
                key_end += 1;
            }

            if key_end > key_start {
                let after_key = if let Some(q) = quote_char {
                    if key_end < bytes.len() && bytes[key_end] == q {
                        key_end + 1
                    } else {
                        0
                    }
                } else {
                    key_end
                };

                if after_key > 0 {
                    let key_lower = input[key_start..key_end].to_ascii_lowercase();
                    if let Some(placeholder) = classify_sensitive_key(&key_lower) {
                        let mut sep_pos = after_key;
                        while sep_pos < bytes.len() && matches!(bytes[sep_pos], b' ' | b'\t') {
                            sep_pos += 1;
                        }
                        if sep_pos < bytes.len() && matches!(bytes[sep_pos], b'=' | b':') {
                            let sep = bytes[sep_pos];
                            let mut val_start = sep_pos + 1;
                            while val_start < bytes.len()
                                && matches!(bytes[val_start], b' ' | b'\t')
                            {
                                val_start += 1;
                            }

                            if val_start < bytes.len()
                                && !input[val_start..].starts_with("[redacted-")
                            {
                                if matches!(bytes[val_start], b'"' | b'\'') {
                                    let vq = bytes[val_start];
                                    let mut val_end = val_start + 1;
                                    let mut escaped = false;
                                    while val_end < bytes.len() {
                                        let b = bytes[val_end];
                                        if escaped {
                                            escaped = false;
                                        } else if b == b'\\' {
                                            escaped = true;
                                        } else if b == vq {
                                            break;
                                        }
                                        val_end += 1;
                                    }
                                    if val_end < bytes.len() && bytes[val_end] == vq {
                                        out.push_str(&input[i..=val_start]);
                                        out.push_str(placeholder);
                                        out.push(vq as char);
                                        i = val_end + 1;
                                        continue;
                                    }
                                } else if sep == b'='
                                    || quote_char.is_some()
                                    || is_single_unquoted_secret(&input[val_start..])
                                {
                                    let mut val_end = val_start;
                                    while val_end < bytes.len()
                                        && !bytes[val_end].is_ascii_whitespace()
                                        && !matches!(
                                            bytes[val_end],
                                            b',' | b';' | b'&' | b')' | b']' | b'}' | b'"' | b'\''
                                        )
                                    {
                                        val_end += 1;
                                    }
                                    if val_end > val_start {
                                        out.push_str(&input[i..val_start]);
                                        out.push_str(placeholder);
                                        i = val_end;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// For unquoted `key: value` pairs (not JSON and not `key=value`), avoid redacting multi-word
/// English error descriptions such as `token: expired after 30 days` while still redacting
/// secret values like `password: MyS3cr3t!` or `token: eyJhbG...`.
fn is_single_unquoted_secret(rest: &str) -> bool {
    let token: &str = rest
        .split(|c: char| {
            c.is_whitespace() || matches!(c, ',' | ';' | '&' | ')' | ']' | '}' | '"' | '\'')
        })
        .next()
        .unwrap_or("");
    if token.is_empty() {
        return false;
    }
    let after = &rest[token.len()..];
    let ends_expression = after.is_empty()
        || after.starts_with('\n')
        || after.starts_with(',')
        || after.starts_with(';')
        || after.starts_with(')')
        || after.starts_with('}')
        || after.starts_with(']');
    if ends_expression {
        return true;
    }
    // High-entropy / secret-like single token (contains digits/symbols or long length).
    token.len() >= 16
        || token.bytes().any(|b| b.is_ascii_digit())
        || token
            .bytes()
            .any(|b| matches!(b, b'_' | b'-' | b'/' | b'+' | b'=' | b'!' | b'@' | b'$'))
}

fn is_standalone_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
}

fn looks_like_jwt(tok: &str) -> bool {
    let mut parts = tok.split('.');
    let (Some(h), Some(p), Some(s), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    h.starts_with("eyJ")
        && p.starts_with("eyJ")
        && h.len() >= 6
        && p.len() >= 6
        && s.len() >= 6
        && [h, p, s].iter().all(|seg| {
            seg.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
}

fn looks_like_prefixed_secret_token(tok: &str) -> bool {
    if let Some(rest) = tok
        .strip_prefix("ghp_")
        .or_else(|| tok.strip_prefix("gho_"))
        .or_else(|| tok.strip_prefix("ghu_"))
        .or_else(|| tok.strip_prefix("ghs_"))
        .or_else(|| tok.strip_prefix("ghr_"))
        .or_else(|| tok.strip_prefix("github_pat_"))
        .or_else(|| tok.strip_prefix("xoxb-"))
        .or_else(|| tok.strip_prefix("xoxp-"))
        .or_else(|| tok.strip_prefix("xoxa-"))
        .or_else(|| tok.strip_prefix("xoxr-"))
        .or_else(|| tok.strip_prefix("xoxs-"))
        .or_else(|| tok.strip_prefix("sk_live_"))
        .or_else(|| tok.strip_prefix("sk_test_"))
        .or_else(|| tok.strip_prefix("rk_live_"))
        .or_else(|| tok.strip_prefix("AIza"))
    {
        return rest.len() >= 10;
    }

    if (tok.starts_with("AKIA") || tok.starts_with("ASIA"))
        && tok.len() == 20
        && tok[4..]
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return true;
    }

    false
}

fn redact_standalone_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let at_start = i == 0 || !is_standalone_token_char(bytes[i - 1]);
        if at_start && is_standalone_token_char(bytes[i]) {
            let mut end = i;
            while end < bytes.len() && is_standalone_token_char(bytes[end]) {
                end += 1;
            }
            let raw_tok = &input[i..end];
            let trimmed_tok = raw_tok.trim_end_matches('.');
            if looks_like_jwt(trimmed_tok) || looks_like_prefixed_secret_token(trimmed_tok) {
                out.push_str(REDACTED_TOKEN);
                out.push_str(&raw_tok[trimmed_tok.len()..]);
                i = end;
                continue;
            }
            out.push_str(raw_tok);
            i = end;
            continue;
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_urls_with_userinfo_queries_and_preserves_error_context() {
        let raw = "HTTP GET failed for (https://alice:hunter2@api.example.com/v1/cb?token=secret123&code=oauth_code#frag): connection timed out";
        let redacted = redact_diagnostic_text(raw);
        assert_eq!(
            redacted,
            "HTTP GET failed for ([redacted-url]): connection timed out"
        );
        assert!(!redacted.contains("alice"));
        assert!(!redacted.contains("hunter2"));
        assert!(!redacted.contains("secret123"));
        assert!(!redacted.contains("api.example.com"));
    }

    #[test]
    fn redacts_custom_scheme_file_data_and_blob_uris() {
        let raw = "redirect to codex://oauth/callback?state=xyz&token=abc failed; fallback file:///home/alice/secret.pdf and data:text/html;base64,PHNjcmlwdD4=";
        let redacted = redact_diagnostic_text(raw);
        assert!(!redacted.contains("codex://"));
        assert!(!redacted.contains("secret.pdf"));
        assert!(!redacted.contains("PHNjcmlwdD4="));
        assert!(redacted.contains("[redacted-url]"));
        assert!(redacted.contains("redirect to"));
        assert!(redacted.contains("failed;"));
    }

    #[test]
    fn redacts_authorization_cookie_and_credential_values() {
        let raw = concat!(
            "request failed\n",
            "Authorization: Bearer synthetic_bearer_tok_987654321\n",
            "Cookie: sessionid=sess_secret_value; csrftoken=csrf_secret_value\n",
            "Set-Cookie: sid=another_secret; HttpOnly; Secure\n",
            "payload {\"username\":\"demo\",\"password\":\"MyVaultPass!99\",\"access_token\":\"tok_abc123\"}\n",
            "query session_id=raw_sess_42&api_key=key_secret_99"
        );
        let redacted = redact_diagnostic_text(raw);
        for forbidden in [
            "synthetic_bearer_tok_987654321",
            "sess_secret_value",
            "csrf_secret_value",
            "another_secret",
            "MyVaultPass!99",
            "tok_abc123",
            "raw_sess_42",
            "key_secret_99",
        ] {
            assert!(
                !redacted.contains(forbidden),
                "leaked `{forbidden}` in: {redacted}"
            );
        }
        assert!(redacted.contains("request failed"));
        assert!(redacted.contains("Authorization: [redacted-token]"));
        assert!(redacted.contains("Cookie: [redacted-cookie]"));
        assert!(redacted.contains("Set-Cookie: [redacted-cookie]"));
        assert!(redacted.contains("\"password\":\"[redacted-credential]\""));
        assert!(redacted.contains("\"access_token\":\"[redacted-token]\""));
    }

    #[test]
    fn redacts_standalone_jwt_github_and_aws_tokens() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signaturePayload12345";
        let gh = "ghp_1234567890abcdefABCDEF1234567890";
        let aws = "AKIAIOSFODNN7EXAMPLE";
        let raw = format!("auth failure with {jwt}, {gh}, and {aws}.");
        let redacted = redact_diagnostic_text(&raw);
        assert_eq!(
            redacted,
            "auth failure with [redacted-token], [redacted-token], and [redacted-token]."
        );
    }

    #[test]
    fn preserves_meaningful_error_messages_without_false_positives() {
        let cases = [
            "Unexpected HTTP status 404",
            "Manifest signature verification failed: invalid signature",
            "Connection refused (os error 111)",
            "Permission denied (os error 13)",
            "failed to resolve app data dir",
            "pdftoppm failed with exit code 1",
            "data: failed to decode JSON",
        ];
        for msg in cases {
            assert_eq!(redact_diagnostic_text(msg), msg);
        }
    }

    #[test]
    fn panic_formatter_redacts_payload_and_strips_home_prefix() {
        let formatted = format_redacted_panic(
            "main",
            Some((
                "/home/alice/projects/Nimble-browser/src-tauri/src/lib.rs",
                42,
                7,
            )),
            "unexpected redirect https://objects.githubusercontent.com/dl?token=signed_secret_123 Cookie: sid=abc",
        );
        assert!(formatted.contains("src-tauri/src/lib.rs:42:7"));
        assert!(!formatted.contains("/home/alice"));
        assert!(!formatted.contains("signed_secret_123"));
        assert!(!formatted.contains("objects.githubusercontent.com"));
        assert!(formatted.contains("[redacted-url]"));
    }
}
