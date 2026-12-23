use chrono::Utc;

use crate::url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cookie {
    pub domain: String,
    pub include_subdomains: bool,
    pub path: String,
    pub https_only: bool,
    pub expires: u64,
    pub name: String,
    pub value: String,
}

#[derive(Debug)]
pub enum CookieFileContentsParseError {
    InvalidHeader,
}

impl Cookie {
    pub fn is_expired(&self) -> bool {
        if self.expires == 0 {
            return false; // Session, never expires
        }

        let now = Utc::now().timestamp();
        if now < 0 {
            return false;
        }

        self.expires < now as u64
    }

    pub fn matches_url(&self, url: &str) -> bool {
        match Url::parse(url) {
            Ok(url) => {
                // Check protocol scheme
                match url.scheme() {
                    "http" => {
                        if self.https_only {
                            return false;
                        }
                    }
                    "https" => {}
                    _ => {
                        // Should never match URLs of protocols other than HTTP(S)
                        return false;
                    }
                }

                // Check host
                if let Some(url_host) = url.host_str() {
                    if self.domain.starts_with(".") && self.include_subdomains {
                        if !url_host.to_lowercase().ends_with(&self.domain)
                            && !url_host
                                .eq_ignore_ascii_case(&self.domain[1..self.domain.len() - 1])
                        {
                            return false;
                        }
                    } else if !url_host.eq_ignore_ascii_case(&self.domain) {
                        return false;
                    }
                } else {
                    return false;
                }

                // Check path
                if !url.path().eq_ignore_ascii_case(&self.path)
                    && !url.path().starts_with(&self.path)
                {
                    return false;
                }
            }
            Err(_) => {
                return false;
            }
        }

        true
    }
}

/// Seconds since the epoch, zero for session cookies. Some of what exports cookies leaves the field
/// empty or has -1 in it for those, or gives times with a fraction.
fn parse_expiration_time(value: &str) -> Option<u64> {
    if value.is_empty() {
        return Some(0);
    }
    let seconds = match value.split_once('.') {
        Some((seconds, fraction))
            if !fraction.is_empty() && fraction.bytes().all(|b| b.is_ascii_digit()) =>
        {
            seconds
        }
        Some(_) => return None,
        None => value,
    };

    seconds
        .parse::<i64>()
        .ok()
        .map(|seconds| seconds.max(0) as u64)
}

pub fn parse_cookie_file_contents(
    cookie_file_contents: &str,
) -> Result<Vec<Cookie>, CookieFileContentsParseError> {
    let mut cookies: Vec<Cookie> = Vec::new();

    for (i, line) in cookie_file_contents.lines().enumerate() {
        if i == 0 {
            // Parsing first line
            if !line.eq("# HTTP Cookie File") && !line.eq("# Netscape HTTP Cookie File") {
                return Err(CookieFileContentsParseError::InvalidHeader);
            }
        } else {
            // Cookies that scripts can't get to are in lines that look like comments
            let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);

            // Ignore comment lines
            if line.starts_with("#") {
                continue;
            }

            // Attempt to parse values
            let mut fields = line.split("\t");
            if fields.clone().count() != 7 {
                continue;
            }
            let domain = fields.next().unwrap().to_string().to_lowercase();
            let include_subdomains = fields.next().unwrap() == "TRUE";
            let path = fields.next().unwrap().to_string();
            let https_only = fields.next().unwrap() == "TRUE";
            let Some(expires) = parse_expiration_time(fields.next().unwrap()) else {
                continue;
            };
            cookies.push(Cookie {
                domain,
                include_subdomains,
                path,
                https_only,
                expires,
                name: fields.next().unwrap().to_string(),
                value: fields.next().unwrap().to_string(),
            });
        }
    }

    Ok(cookies)
}
