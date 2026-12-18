//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    fn extract_help_flags(help: &str) -> BTreeSet<String> {
        let mut flags = BTreeSet::new();
        let mut in_options = false;

        for line in help.lines() {
            if line.trim() == "Options:" {
                in_options = true;
                continue;
            }
            if !in_options {
                continue;
            }
            let trimmed = line.trim_start();
            let indent = line.len() - trimmed.len();
            if indent > 6 || !trimmed.starts_with('-') {
                continue;
            }
            for token in trimmed.split(|c: char| c.is_whitespace() || c == ',') {
                if token.is_empty() {
                    continue;
                }
                if let Some(rest) = token.strip_prefix("--") {
                    if !rest.is_empty()
                        && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    {
                        flags.insert(token.to_string());
                    } else {
                        break;
                    }
                } else if let Some(rest) = token.strip_prefix('-') {
                    if rest.len() == 1 && rest.chars().all(|c| c.is_ascii_alphabetic()) {
                        flags.insert(token.to_string());
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
        }

        flags
    }

    fn extract_man_option_flags(man_page: &str) -> BTreeSet<String> {
        let mut flags = BTreeSet::new();
        let mut in_options = false;
        let mut after_tp = false;

        for line in man_page.lines() {
            if let Some(section) = line.strip_prefix(".SH ") {
                in_options = section.trim().trim_matches('"') == "OPTIONS";
                after_tp = false;
                continue;
            }
            if !in_options {
                continue;
            }
            if line.trim() == ".TP" {
                after_tp = true;
                continue;
            }
            if !after_tp {
                continue;
            }
            after_tp = false;

            let normalized = line.replace("\\-", "-");
            for token in normalized.split(|c: char| c.is_whitespace() || c == '"' || c == ',') {
                if let Some(rest) = token.strip_prefix("--")
                    && !rest.is_empty()
                    && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                {
                    flags.insert(token.to_string());
                } else if let Some(rest) = token.strip_prefix('-')
                    && rest.len() == 1
                    && rest.chars().all(|c| c.is_ascii_alphabetic())
                {
                    flags.insert(token.to_string());
                }
            }
        }

        flags
    }

    fn extract_man_env_vars(man_page: &str) -> BTreeSet<String> {
        let mut vars = BTreeSet::new();
        let mut in_env = false;
        let mut after_tp = false;

        for line in man_page.lines() {
            if let Some(section) = line.strip_prefix(".SH ") {
                in_env = section.trim().trim_matches('"') == "ENVIRONMENT";
                after_tp = false;
                continue;
            }
            if !in_env {
                continue;
            }
            if line.trim() == ".TP" {
                after_tp = true;
                continue;
            }
            if !after_tp {
                continue;
            }
            after_tp = false;

            for token in line.split(|c: char| c.is_whitespace() || c == '"' || c == ',') {
                if token.starts_with("MONOLITH_")
                    && token
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                {
                    vars.insert(token.to_string());
                }
            }
        }

        vars
    }

    fn extract_source_env_vars(source: &str) -> BTreeSet<String> {
        let mut vars = BTreeSet::new();
        for (start, _) in source.match_indices("\"MONOLITH_") {
            let rest = &source[start + 1..];
            if let Some(end) = rest.find('"') {
                let candidate = &rest[..end];
                if candidate
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                {
                    vars.insert(candidate.to_string());
                }
            }
        }

        vars
    }

    #[test]
    fn man_page_documents_every_cli_option_and_browser_env_var() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let man_page = fs::read_to_string(manifest_dir.join("man/monolith.1")).unwrap();
        let browser_source = fs::read_to_string(manifest_dir.join("src/browser.rs")).unwrap();

        let output = crate::cli::monolith_writing_files()
            .arg("--help")
            .output()
            .unwrap();
        assert!(output.status.success());
        let help = String::from_utf8(output.stdout).unwrap();

        let help_flags = extract_help_flags(&help);
        let man_flags = extract_man_option_flags(&man_page);
        assert!(help_flags.contains("--help"));
        assert!(help_flags.contains("--header"));
        assert_eq!(man_flags, help_flags);

        let browser_vars = extract_source_env_vars(&browser_source);
        let man_vars = extract_man_env_vars(&man_page);
        assert!(browser_vars.contains("MONOLITH_BROWSER"));
        assert_eq!(man_vars, browser_vars);
    }
}
