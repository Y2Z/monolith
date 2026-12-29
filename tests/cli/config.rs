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

    use monolith::url::EMPTY_IMAGE_DATA_URL;

    fn write_default_config(root: &Path, contents: &str) {
        #[cfg(windows)]
        let dir = root.join("Monolith");
        #[cfg(not(windows))]
        let dir = root.join("monolith");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("monolith.conf"), contents).unwrap();
    }

    fn with_config_root(cmd: &mut assert_cmd::Command, root: &Path) {
        #[cfg(windows)]
        cmd.env("LOCALAPPDATA", root);
        #[cfg(not(windows))]
        cmd.env("XDG_CONFIG_HOME", root);
    }

    fn extract_config_struct_keys(source: &str) -> BTreeSet<String> {
        let mut keys = BTreeSet::new();
        let mut in_struct = false;

        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed == "pub(crate) struct Config {" {
                in_struct = true;
                continue;
            }
            if !in_struct {
                continue;
            }
            if trimmed == "}" {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("pub(crate) ")
                && let Some((name, _)) = rest.split_once(':')
            {
                keys.insert(name.trim().to_string());
            }
        }

        keys
    }

    fn extract_sample_config_keys(sample: &str) -> BTreeSet<String> {
        let mut keys = BTreeSet::new();
        for line in sample.lines() {
            if let Some(rest) = line.strip_prefix('#')
                && rest.starts_with(|c: char| c.is_ascii_lowercase())
                && let Some((name, _)) = rest.split_once('=')
            {
                keys.insert(name.trim().to_string());
            }
        }
        keys
    }

    fn uncomment_sample_config(sample: &str, cookie_path: &Path) -> String {
        let cookie_str = cookie_path.display().to_string();
        let mut out = String::new();
        let mut in_array = false;

        for line in sample.lines() {
            let emitted = if in_array {
                let stripped = line.strip_prefix('#').unwrap_or(line);
                if stripped.trim() == "]" {
                    in_array = false;
                }
                stripped.to_string()
            } else if let Some(rest) = line.strip_prefix('#')
                && rest.starts_with(|c: char| c.is_ascii_lowercase())
            {
                if rest.trim_end().ends_with('[') {
                    in_array = true;
                }
                rest.replace("/path/to/cookies.txt", &cookie_str)
            } else {
                line.to_string()
            };
            out.push_str(&emitted);
            out.push('\n');
        }

        out
    }

    #[test]
    fn loads_default_config_and_allows_cli_overrides() {
        let dir = tempfile::tempdir().unwrap();
        write_default_config(
            dir.path(),
            "# Default settings\n\
             remove_images = true\n\
             remove_elements = [\n\
                 # Drop sidebars and nested footers\n\
                 aside \"main footer\"\n\
             ]\n",
        );

        let html = "<html><body><aside>ad</aside><main><footer>foot</footer><p>keep</p></main>\
            <img src=\"data:image/png,HELLO_IMG\"></body></html>";
        let mut cmd = crate::cli::monolith();
        with_config_root(&mut cmd, dir.path());
        let out = cmd.arg("-").write_stdin(html).output().unwrap();

        assert_eq!(out.status.code(), Some(0));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("<p>keep</p>"));
        assert!(!stdout.contains("<aside>"));
        assert!(!stdout.contains("foot"));
        assert!(stdout.contains(EMPTY_IMAGE_DATA_URL));
        assert!(!stdout.contains("HELLO_IMG"));

        // Passing -c "" skips the default config
        let mut clean = crate::cli::monolith();
        with_config_root(&mut clean, dir.path());
        let out = clean
            .args(["-c", "", "-"])
            .write_stdin(html)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("<aside>ad</aside>"));
        assert!(stdout.contains("<footer>foot</footer>"));
        assert!(!stdout.contains(EMPTY_IMAGE_DATA_URL));
        assert!(stdout.contains("HELLO_IMG"));
    }

    #[test]
    fn explicit_config_file_and_output_format_flag() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("custom.conf");
        fs::write(
            &conf,
            "output_format = MHTML\n\
             remove_js = true\n\
             wipe_elements = [a]\n",
        )
        .unwrap();

        let html = "<html><head><title>Test</title></head><body>\
            <script>alert(1)</script><a href=\"https://example.com\">link</a></body></html>";
        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("-c")
            .arg(&conf)
            .arg("-")
            .write_stdin(html)
            .output()
            .unwrap();

        assert_eq!(out.status.code(), Some(0));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("Content-Type: multipart/related"));
        assert!(!stdout.contains("alert(1)"));

        // CLI --output-format overrides config's output_format
        let mut override_cmd = crate::cli::monolith();
        let out = override_cmd
            .arg("-c")
            .arg(&conf)
            .args(["--output-format", "HTML", "-"])
            .write_stdin(html)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(!stdout.contains("Content-Type: multipart/related"));
        assert!(!stdout.contains("alert(1)"));
        assert!(stdout.contains("link"));
        assert!(!stdout.contains("example.com"));
    }

    #[test]
    fn later_keys_override_earlier_ones() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("override.conf");
        fs::write(
            &conf,
            "output_format = MHTML\n\
             output_format = HTML\n\
             remove_images = yes\n\
             remove_images = no\n\
             base_url = \"https://example.com/#top\"\n\
             headers = [\"X-Tag: a#b\"]\n\
             remove_elements = [p]\n\
             remove_elements = [aside \"main footer\"]\n",
        )
        .unwrap();

        let html = "<html><body><main><footer>drop-footer</footer><p>keep</p></main>\
            <aside>drop</aside><img src=\"data:image/png,HELLO_IMG\"></body></html>";
        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("-c")
            .arg(&conf)
            .arg("-")
            .write_stdin(html)
            .output()
            .unwrap();

        assert_eq!(out.status.code(), Some(0));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(!stdout.contains("Content-Type: multipart/related"));
        assert!(stdout.contains("<p>keep</p>"));
        assert!(stdout.contains("https://example.com/#top"));
        assert!(stdout.contains("HELLO_IMG"));
        assert!(!stdout.contains(EMPTY_IMAGE_DATA_URL));
        assert!(!stdout.contains("<aside>"));
        assert!(!stdout.contains("drop-footer"));
    }

    #[test]
    fn config_with_byte_order_mark() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("bom.conf");
        fs::write(&conf, "\u{feff}# Saved on Windows\nremove_images = true\n").unwrap();

        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("-c")
            .arg(&conf)
            .arg("-")
            .write_stdin("<img src=\"data:image/png,HELLO_IMG\">")
            .output()
            .unwrap();

        assert_eq!(out.status.code(), Some(0));
        assert!(!String::from_utf8_lossy(&out.stdout).contains("HELLO_IMG"));
    }

    #[test]
    fn cli_whitelist_works_with_config_domains() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("domains.conf");
        fs::write(&conf, "domains = [\n  # Allowed\n  example.com\n]\n").unwrap();

        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("-c")
            .arg(&conf)
            .args(["-W", "-"])
            .write_stdin("<p>ok</p>")
            .output()
            .unwrap();

        assert_eq!(out.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&out.stdout).contains("<p>ok</p>"));
    }

    #[test]
    fn reference_config_documents_every_option_and_parses_cleanly() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let sample_path = manifest_dir.join("assets/monolith.conf");
        let sample = fs::read_to_string(&sample_path).unwrap();
        let config_source = fs::read_to_string(manifest_dir.join("src/config.rs")).unwrap();

        let config_keys = extract_config_struct_keys(&config_source);
        let sample_keys = extract_sample_config_keys(&sample);
        assert!(!config_keys.is_empty());
        assert_eq!(sample_keys, config_keys);

        // Reference file as-is (all commented out) is valid
        let mut as_is = crate::cli::monolith();
        let out = as_is
            .arg("-c")
            .arg(&sample_path)
            .arg("-")
            .write_stdin("<p>ok</p>")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&out.stdout).contains("<p>ok</p>"));

        // Every uncommented example option in assets/monolith.conf parses cleanly
        let dir = tempfile::tempdir().unwrap();
        let cookies = dir.path().join("cookies.txt");
        fs::write(&cookies, "# Netscape HTTP Cookie File\n").unwrap();
        let active_conf = dir.path().join("monolith.conf");
        fs::write(&active_conf, uncomment_sample_config(&sample, &cookies)).unwrap();

        let html = "<aside>x</aside><main><footer>foot</footer><p>ok</p></main>";
        let mut active = crate::cli::monolith();
        let out = active
            .arg("-c")
            .arg(&active_conf)
            .arg("-")
            .write_stdin(html)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("<p>ok</p>"));
        assert!(!stdout.contains("<aside>"));
        assert!(!stdout.contains("foot"));
    }
}

//  ███████╗ █████╗ ██╗██╗     ██╗███╗   ██╗ ██████╗
//  ██╔════╝██╔══██╗██║██║     ██║████╗  ██║██╔════╝
//  █████╗  ███████║██║██║     ██║██╔██╗ ██║██║  ███╗
//  ██╔══╝  ██╔══██║██║██║     ██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║██║███████╗██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚═╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod failing {
    use std::fs;

    #[test]
    fn missing_explicit_config_fails() {
        let mut cmd = crate::cli::monolith();
        let out = cmd
            .args(["-c", "/nonexistent/monolith.conf", "-"])
            .write_stdin("<p>hi</p>")
            .output()
            .unwrap();

        assert_eq!(out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&out.stderr).contains("could not read config file"));
    }

    #[test]
    fn invalid_config_reports_line_number() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("bad.conf");
        fs::write(&conf, "# comment\nunknown_setting = true\n").unwrap();

        let mut cmd = crate::cli::monolith();
        let out = cmd
            .arg("-c")
            .arg(&conf)
            .arg("-")
            .write_stdin("<p>hi</p>")
            .output()
            .unwrap();

        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(":2:"), "{stderr}");
        assert!(stderr.contains("unknown option"), "{stderr}");
    }

    #[test]
    fn rejects_invalid_syntax_and_values() {
        let cases = [
            ("just_a_key\n", "expected \"key = value\""),
            ("nope = true\n", "unknown option"),
            ("isolate = maybe\n", "invalid boolean"),
            ("timeout = abc\n", "invalid timeout"),
            ("domains = example.com\n", "expected '['"),
            ("domains = [\n a.test\n", "unclosed '['"),
            ("domains = [a.test] extra\n", "unexpected text after ']'"),
            ("headers = [\"NoColon\"]\n", "invalid header"),
            ("browser_viewport = 0x100\n", "browser_viewport"),
            ("browser_wait = -1\n", "invalid browser_wait"),
            ("browser_color_scheme = sepia\n", "browser_color_scheme"),
            ("user_agent = \"Firefox\n", "unterminated quoted string"),
            (
                "user_agent = \"Firefox\" extra\n",
                "unexpected text after closing quote",
            ),
        ];

        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("invalid.conf");
        for (contents, expected) in cases {
            fs::write(&conf, contents).unwrap();
            let mut cmd = crate::cli::monolith();
            let out = cmd
                .arg("-c")
                .arg(&conf)
                .arg("-")
                .write_stdin("<p>hi</p>")
                .output()
                .unwrap();

            assert_eq!(out.status.code(), Some(1));
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                stderr.contains(expected),
                "expected {:?} in stderr for {:?}, got {:?}",
                expected,
                contents,
                stderr
            );
        }
    }

    #[test]
    fn whitelist_without_domains_fails() {
        let mut cmd = crate::cli::monolith();
        let out = cmd
            .args(["-W", "-"])
            .write_stdin("<p>hi</p>")
            .output()
            .unwrap();

        assert_eq!(out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&out.stderr).contains("--whitelist requires"));
    }
}
