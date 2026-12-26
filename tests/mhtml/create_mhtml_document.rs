//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    #[cfg(feature = "cli")]
    use std::env;
    use std::fs;
    #[cfg(feature = "cli")]
    use std::path::MAIN_SEPARATOR;
    use url::Url;

    use monolith::core::{
        MonolithOptions, MonolithOutputFormat, create_monolithic_document_from_data,
    };
    #[cfg(feature = "cli")]
    use monolith::mhtml::MHTML_BOUNDARY;
    use monolith::mhtml::parse_mhtml;
    use monolith::session::Session;
    use monolith::url::parse_data_url;

    /// Returns what's between the given prefix and the closing quote.
    fn attr_value<'a>(text: &'a str, prefix: &str) -> &'a str {
        let start: usize = text.find(prefix).expect(prefix) + prefix.len();
        let end: usize = start + text[start..].find('"').unwrap();
        &text[start..end]
    }

    fn silent_session(output_format: MonolithOutputFormat) -> Session {
        let options = MonolithOptions {
            silent: true,
            output_format,
            ..Default::default()
        };
        Session::new(None, None, options).unwrap()
    }

    #[test]
    fn mhtml_to_html() {
        let data = fs::read("tests/_data_/mhtml/chrome.mhtml").unwrap();
        let session = silent_session(MonolithOutputFormat::HTML);

        let doc = create_monolithic_document_from_data(session, data, None, None).unwrap();
        let result = String::from_utf8_lossy(&doc.data);

        assert_eq!(doc.title, Some("Archived page".to_string()));

        // Assets get embedded straight from the archive
        let (media_type, _charset, data) =
            parse_data_url(&Url::parse(attr_value(&result, r#"<img src=""#)).unwrap());
        assert_eq!(media_type, "image/png");
        assert_eq!(data, b"\x89PNG\r\n\x1a\n");

        // ...including the ones referenced by stylesheets
        let css = &result[result.find("<style>").unwrap()..result.find("</style>").unwrap()];
        let (media_type, _charset, data) =
            parse_data_url(&Url::parse(attr_value(css, r#"url(""#)).unwrap());
        assert_eq!(media_type, "image/gif");
        assert_eq!(data, b"GIF89a");

        // Frames are referenced by cid: URLs
        assert!(result.contains(r#"<iframe src="data:text/html"#));
        assert!(!result.contains("cid:"));
        // Assets that aren't in the archive remain remote references
        assert!(result.contains(r#"<img src="https://example.com/missing.png">"#));
    }

    #[test]
    fn mhtml_to_mhtml() {
        let data = fs::read("tests/_data_/mhtml/chrome.mhtml").unwrap();
        let session = silent_session(MonolithOutputFormat::MHTML);

        let doc = create_monolithic_document_from_data(session, data, None, None).unwrap();
        let archive = parse_mhtml(&doc.data, None).unwrap();

        assert_eq!(
            archive.root().url.as_ref().unwrap().as_str(),
            "https://example.com/page/"
        );
        assert!(
            archive
                .get(&Url::parse("https://example.com/page/img.png").unwrap())
                .is_some()
        );
        assert!(
            archive
                .get(&Url::parse("https://example.com/page/bg.gif").unwrap())
                .is_some()
        );
        assert!(
            archive
                .get(&Url::parse("cid:frame-2@mhtml.blink").unwrap())
                .is_some()
        );
    }

    #[test]
    fn srcset_candidates_get_saved() {
        let dir = std::env::current_dir().unwrap().join("tests/_data_/svg");
        let page_url = Url::from_file_path(dir.join("index.html")).unwrap();
        let image_url = Url::from_file_path(dir.join("image.svg")).unwrap();
        let icons_url = Url::from_file_path(dir.join("icons.svg")).unwrap();
        let html =
            r#"<img srcset="image.svg 1x"><picture><source srcset="icons.svg"><img></picture>"#;
        let session = silent_session(MonolithOutputFormat::MHTML);

        let doc = create_monolithic_document_from_data(
            session,
            html.as_bytes().to_vec(),
            None,
            Some(page_url.to_string()),
        )
        .unwrap();
        let archive = parse_mhtml(&doc.data, None).unwrap();

        // The page points at the candidates, so they have to be in the archive
        assert!(archive.contains(&image_url));
        assert!(archive.contains(&icons_url));
    }

    #[cfg(feature = "cli")]
    #[test]
    fn local_file_to_mhtml_and_back() {
        let cwd: String = env::current_dir()
            .unwrap()
            .to_str()
            .unwrap()
            .replace("\\", "/");
        let file_url_protocol: &str = if cfg!(windows) { "file:///" } else { "file://" };

        let out = crate::cli::monolith()
            .args(["-F", "MHTML"])
            .arg(format!(
                "tests{s}_data_{s}basic{s}local-file.html",
                s = MAIN_SEPARATOR
            ))
            .output()
            .unwrap();
        let mhtml = out.stdout;

        let text = String::from_utf8_lossy(&mhtml);
        assert!(text.starts_with("From: <Saved by Monolith>\r\nSnapshot-Content-Location: "));
        assert!(text.contains("\r\nDate: "));
        assert!(text.contains(&format!("boundary=\"{}\"", MHTML_BOUNDARY)));
        assert!(text.ends_with(&format!("--{}--\r\n", MHTML_BOUNDARY)));

        let archive = parse_mhtml(&mhtml, None).unwrap();
        assert_eq!(
            archive.root().url.as_ref().unwrap().as_str(),
            format!(
                "{}{}/tests/_data_/basic/local-file.html",
                file_url_protocol, cwd
            )
        );
        assert_eq!(archive.root().charset, "utf-8");
        let script_url = Url::parse(&format!(
            "{}{}/tests/_data_/basic/local-script.js",
            file_url_protocol, cwd
        ))
        .unwrap();
        assert_eq!(
            archive.get(&script_url).unwrap().data,
            fs::read("tests/_data_/basic/local-script.js").unwrap()
        );

        // Turning it back into HTML gets the script embedded, without touching the filesystem
        let session = silent_session(MonolithOutputFormat::HTML);
        let doc = create_monolithic_document_from_data(session, mhtml, None, None).unwrap();
        let html = String::from_utf8_lossy(&doc.data);
        assert!(html.contains(r#"document.body.style.backgroundColor = "green";"#));
        assert!(!html.contains("local-script.js"));
    }
}
