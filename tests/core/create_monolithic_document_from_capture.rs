//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::cookies::Cookie;
    use monolith::core::{
        MonolithError, MonolithOptions, MonolithOutputFormat,
        create_monolithic_document_from_capture,
    };
    use monolith::replay::{CapturedAsset, CapturedPage, HttpDetails, Redirect};
    use monolith::session::Session;

    fn session() -> Session {
        let options = MonolithOptions {
            silent: true,
            remove_images: true,
            ..Default::default()
        };

        Session::new(None, None, options).unwrap()
    }

    fn asset(url: &str, destination: &str, content_type: &str, data: &str) -> CapturedAsset {
        CapturedAsset {
            content_type: content_type.to_string(),
            data: data.as_bytes().to_vec(),
            destination: destination.to_string(),
            is_reusable: true,
            method: "GET".to_string(),
            status: 200,
            urls: vec![url.to_string()],
            ..Default::default()
        }
    }

    fn page() -> CapturedPage {
        CapturedPage {
            assets: vec![
                asset(
                    "https://a.b/",
                    "document",
                    "text/html",
                    "<html><head><title>Before</title><script src=\"a.js\"></script></head></html>",
                ),
                asset(
                    "https://a.b/a.js",
                    "script",
                    "text/javascript",
                    "run(location.href);",
                ),
                asset("https://a.b/api", "", "application/json", "{}"),
            ],
            content_type: "text/html".to_string(),
            html: "<html><head><title>After</title></head><body>Rendered</body></html>".to_string(),
            adopted_style_marker: None,
            title: "After".to_string(),
            url: "https://a.b/".to_string(),
        }
    }

    #[test]
    fn replays_responses_if_scripts_are_kept() {
        let doc = create_monolithic_document_from_capture(session(), page()).unwrap();
        let html = String::from_utf8_lossy(&doc.data);

        assert_eq!(doc.title, Some("After".to_string()));
        assert_eq!(doc.final_url.unwrap().as_str(), "https://a.b/");
        assert!(html.contains("data-monolith-url=\"https://a.b/api\""));
        assert!(html.contains("PAGE_URL=\"https://a.b/\""));
        assert!(html.contains("run(__monolithLocation.href);"));
        assert!(!html.contains("Rendered"));
    }

    #[test]
    fn freezes_the_page_without_scripts() {
        let mut session = session();
        session.options.remove_js = true;

        let doc = create_monolithic_document_from_capture(session, page()).unwrap();
        let html = String::from_utf8_lossy(&doc.data);

        assert_eq!(doc.title, Some("After".to_string()));
        assert!(html.contains("Rendered"));
        assert!(!html.contains("data-monolith-url"));
    }

    #[test]
    fn freezes_the_page_for_mhtml() {
        let mut session = session();
        session.options.output_format = MonolithOutputFormat::MHTML;

        let doc = create_monolithic_document_from_capture(session, page()).unwrap();

        assert!(!String::from_utf8_lossy(&doc.data).contains("data-monolith-url"));
    }

    #[test]
    fn freezes_the_page_with_cookies() {
        let options = MonolithOptions {
            silent: true,
            remove_images: true,
            ..Default::default()
        };
        let cookies = vec![Cookie {
            domain: "a.b".to_string(),
            include_subdomains: false,
            path: "/".to_string(),
            https_only: true,
            expires: 0,
            name: "session".to_string(),
            value: "secret".to_string(),
        }];
        let session = Session::new(None, Some(cookies), options).unwrap();

        let doc = create_monolithic_document_from_capture(session, page()).unwrap();
        let html = String::from_utf8_lossy(&doc.data);

        assert!(html.contains("Rendered"));
        assert!(!html.contains("data-monolith-url"));
    }

    #[test]
    fn freezes_the_page_with_credentials_or_auth_headers() {
        let mut with_credentials = page();
        with_credentials.url = "https://user:secret@a.b/".to_string();
        let doc = create_monolithic_document_from_capture(session(), with_credentials).unwrap();
        let html = String::from_utf8_lossy(&doc.data);

        assert!(html.contains("Rendered"));
        assert!(!html.contains("data-monolith-url"));
        assert!(!html.contains("user:secret"));
        assert_eq!(doc.final_url.unwrap().as_str(), "https://a.b/");

        for header in [("Authorization", "Bearer tok"), ("Cookie", "s=1")] {
            let options = MonolithOptions {
                silent: true,
                remove_images: true,
                headers: vec![(header.0.to_string(), header.1.to_string())],
                ..Default::default()
            };
            let session = Session::new(None, None, options).unwrap();
            let doc = create_monolithic_document_from_capture(session, page()).unwrap();
            let html = String::from_utf8_lossy(&doc.data);

            assert!(html.contains("Rendered"));
            assert!(!html.contains("data-monolith-url"));
        }
    }

    #[cfg(feature = "browser")]
    #[test]
    fn replays_authenticated_captures_when_unsafe_replay_is_enabled() {
        let options = MonolithOptions {
            silent: true,
            remove_images: true,
            browser_unsafe_replay: Some(true),
            ..Default::default()
        };
        let cookies = vec![Cookie {
            domain: "a.b".to_string(),
            include_subdomains: false,
            path: "/".to_string(),
            https_only: true,
            expires: 0,
            name: "session".to_string(),
            value: "secret".to_string(),
        }];
        let session = Session::new(None, Some(cookies), options).unwrap();

        let mut with_credentials = page();
        with_credentials.url = "https://user:secret@a.b/".to_string();
        let doc = create_monolithic_document_from_capture(session, with_credentials).unwrap();
        let html = String::from_utf8_lossy(&doc.data);

        assert!(html.contains("data-monolith-url=\"https://a.b/api\""));
        assert!(html.contains("PAGE_URL=\"https://a.b/\""));
        assert!(!html.contains("user:secret"));
        assert!(!html.contains("Rendered"));
    }

    #[test]
    fn strips_sensitive_headers_and_redirect_credentials_when_recording() {
        let mut session = session();
        session.options.output_format = MonolithOutputFormat::WARC;

        let mut captured = page();
        captured.assets[2].http = HttpDetails {
            http_version: "HTTP/1.1".to_string(),
            request_headers: vec![
                ("Cookie".to_string(), "s=1".to_string()),
                ("Authorization".to_string(), "Bearer secret".to_string()),
                ("Proxy-Authorization".to_string(), "Basic abc".to_string()),
                ("Referer".to_string(), "https://u:p@a.b/from".to_string()),
            ],
            response_headers: vec![
                ("Set-Cookie".to_string(), "s=2; HttpOnly".to_string()),
                ("Location".to_string(), "https://u:p@a.b/next".to_string()),
            ],
            redirects: vec![Redirect {
                method: "GET".to_string(),
                request_headers: vec![
                    ("Cookie".to_string(), "s=1".to_string()),
                    ("Referer".to_string(), "https://u:p@a.b/ref".to_string()),
                ],
                response_headers: vec![
                    ("Set-Cookie".to_string(), "r=1".to_string()),
                    ("Location".to_string(), "https://u:p@a.b/api".to_string()),
                ],
                status: 302,
                status_text: "Found".to_string(),
                url: "https://u:p@a.b/old".to_string(),
            }],
            ..Default::default()
        };

        let doc = create_monolithic_document_from_capture(session, captured).unwrap();
        let warc = String::from_utf8_lossy(&doc.data);

        assert!(!warc.contains("u:p@"));
        assert!(!warc.contains("Cookie: s=1"));
        assert!(!warc.contains("Authorization:"));
        assert!(!warc.contains("Proxy-Authorization:"));
        assert!(!warc.contains("Set-Cookie:"));
        assert!(warc.contains("https://a.b/from"));
        assert!(warc.contains("https://a.b/next"));
        assert!(warc.contains("https://a.b/old"));
    }

    #[test]
    fn freezes_the_page_if_original_document_is_missing() {
        let mut page = page();
        page.assets.remove(0);

        let doc = create_monolithic_document_from_capture(session(), page).unwrap();

        assert!(String::from_utf8_lossy(&doc.data).contains("Rendered"));
    }

    #[test]
    fn embeds_captured_assets_into_frozen_pages() {
        let mut page = page();
        page.assets.remove(0);
        page.assets.push(asset(
            "https://a.b/a.css",
            "style",
            "text/css",
            "p { color: red; }",
        ));
        page.html =
            "<html><head><link rel=\"stylesheet\" href=\"a.css\"></head></html>".to_string();

        let doc = create_monolithic_document_from_capture(session(), page).unwrap();

        assert!(String::from_utf8_lossy(&doc.data).contains("<style>"));
    }

    #[test]
    fn parses_snapshot_json() {
        let json = r#"{
            "contentType": "text/html",
            "html": "<!doctype html><html><head><title>Snap</title></head><body>Hi</body></html>",
            "adoptedStyleMarker": "abc123",
            "title": "Snap",
            "url": "https://example.com/page"
        }"#;

        let page = CapturedPage::from_snapshot_json(json).unwrap();

        assert_eq!(page.content_type, "text/html");
        assert_eq!(page.title, "Snap");
        assert_eq!(page.url, "https://example.com/page");
        assert_eq!(page.adopted_style_marker.as_deref(), Some("abc123"));
        assert!(page.html.contains("<body>Hi</body>"));
        assert!(page.assets.is_empty());

        assert!(CapturedPage::from_snapshot_json("not json").is_err());
        assert!(CapturedPage::from_snapshot_json("[]").is_err());
        assert!(matches!(
            CapturedPage::from_snapshot_json("{}"),
            Err(MonolithError::InvalidInput(_))
        ));
        assert!(matches!(
            CapturedPage::from_snapshot_json(r#"{"url": "not a url"}"#),
            Err(MonolithError::InvalidInput(_))
        ));

        let malformed = CapturedPage {
            url: "not a url".to_string(),
            html: "<html><body>hi</body></html>".to_string(),
            ..Default::default()
        };
        assert!(matches!(
            create_monolithic_document_from_capture(session(), malformed),
            Err(MonolithError::InvalidInput(_))
        ));
    }
}
