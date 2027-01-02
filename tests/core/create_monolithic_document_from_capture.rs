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
    use monolith::csp::Destination;
    use monolith::html;
    use monolith::replay::{CapturedAsset, CapturedPage, HttpDetails, Redirect};
    use monolith::session::Session;
    use monolith::url::Url;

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

    fn capture_csp(
        header: Option<&str>,
        head_html: &str,
        extra_assets: Vec<CapturedAsset>,
    ) -> (monolith::csp::Policies, Vec<String>, Vec<u8>) {
        let mut doc_asset = asset(
            "https://a.b/",
            "document",
            "text/html",
            &format!("<html><head>{head_html}</head><body></body></html>"),
        );
        if let Some(csp) = header {
            doc_asset.http.response_headers =
                vec![("Content-Security-Policy".to_string(), csp.to_string())];
        }
        let mut assets = vec![doc_asset];
        assets.extend(extra_assets);
        let captured = CapturedPage {
            assets,
            content_type: "text/html".to_string(),
            html: "<html><body>Rendered</body></html>".to_string(),
            adopted_style_marker: None,
            title: "App".to_string(),
            url: "https://a.b/".to_string(),
        };
        let doc = create_monolithic_document_from_capture(session(), captured).unwrap();
        let dom = html::html_to_dom(&doc.data, "utf-8".to_string());
        let saved_origin = Url::parse("file:///saved.html").unwrap();
        let policies = html::document_policies(&dom.document, &saved_origin, None);
        (policies, html::csp_meta_contents(&dom.document), doc.data)
    }

    #[test]
    fn replayed_modules_are_allowed_by_rewritten_csp() {
        let blob = Url::parse("blob:null/module").unwrap();
        let remote = Url::parse("https://a.b/app.js").unwrap();
        let app = || {
            asset(
                "https://a.b/app.js",
                "script",
                "text/javascript",
                "export const x = 1;",
            )
        };
        let plain = r#"<script type="module" src="/app.js"></script>"#;
        let nonced = r#"<script type="module" src="/app.js" nonce="abc"></script>"#;
        let meta = r#"<meta http-equiv="Content-Security-Policy" content="script-src 'self'">"#;

        for (header, head_html) in [
            (Some("script-src 'self'"), plain.to_string()),
            (Some("default-src 'self'"), plain.to_string()),
            (Some("script-src 'self' 'unsafe-inline'"), plain.to_string()),
            (Some("script-src 'nonce-abc'"), nonced.to_string()),
            (
                Some("script-src 'nonce-abc' 'strict-dynamic'"),
                nonced.to_string(),
            ),
            (Some("script-src-elem 'self'"), plain.to_string()),
            (None, format!("{meta}{plain}")),
        ] {
            let (policies, metas, data) = capture_csp(header, &head_html, vec![app()]);
            let dom = html::html_to_dom(&data, "utf-8".to_string());
            let script = html::find_nodes(&dom.document, vec!["html", "head", "script"])
                .into_iter()
                .find(|n| {
                    html::get_node_attr(n, "type").as_deref() == Some("module")
                        && html::get_node_attr(n, "src").is_some()
                })
                .expect("rewritten module script should be present");
            let src = Url::parse(&html::get_node_attr(&script, "src").unwrap()).unwrap();
            let nonce = html::get_node_attr(&script, "nonce");

            assert!(
                policies.allows(Destination::Script, &src, nonce.as_deref(), None, false),
                "header={header:?}: {metas:?} blocked module src {src}"
            );
            assert!(
                policies.allows(Destination::Script, &blob, None, None, false),
                "header={header:?}: {metas:?} blocked blob module"
            );
            assert!(
                !policies.allows(Destination::Script, &remote, nonce.as_deref(), None, false),
                "header={header:?}: {metas:?} allowed remote script"
            );
        }

        // Disallowed or integrity-failing module scripts must not loosen CSP with data: or blob:
        let data_url = Url::parse("data:text/javascript,alert(1)").unwrap();
        let bad_sri = r#"<script type="module" src="/app.js" integrity="sha256-AAAA"></script>"#;
        for (csp, head_html) in [("script-src 'none'", plain), ("script-src 'self'", bad_sri)] {
            let (policies, metas, _) = capture_csp(Some(csp), head_html, vec![app()]);
            assert!(
                !policies.allows(Destination::Script, &data_url, None, None, false),
                "csp={csp}: {metas:?} should not allow data:"
            );
            assert!(
                !policies.allows(Destination::Script, &blob, None, None, false),
                "csp={csp}: {metas:?} should not allow blob:"
            );
        }
    }

    #[test]
    fn replayed_inline_and_dynamic_imports_allow_blob_modules_under_csp() {
        let blob = Url::parse("blob:null/module").unwrap();
        let remote = Url::parse("https://a.b/chunk.js").unwrap();
        let chunk = || {
            asset(
                "https://a.b/chunk.js",
                "script",
                "text/javascript",
                "export const y = 2;",
            )
        };
        let main = || {
            asset(
                "https://a.b/main.js",
                "script",
                "text/javascript",
                r#"import("./chunk.js");"#,
            )
        };

        for (csp, head_html, extra, allow_blob) in [
            (
                "script-src 'nonce-abc'",
                r#"<script type="module" nonce="abc">import "./chunk.js";</script>"#,
                vec![chunk()],
                true,
            ),
            (
                "script-src 'nonce-abc'",
                r#"<script nonce="abc">import("./chunk.js");</script>"#,
                vec![chunk()],
                true,
            ),
            (
                "script-src 'self'",
                r#"<script src="/main.js"></script>"#,
                vec![main(), chunk()],
                true,
            ),
            (
                "script-src 'unsafe-inline'",
                r#"<script type="module">import "./chunk.js";</script>"#,
                vec![chunk()],
                false,
            ),
            (
                "script-src 'self' 'unsafe-inline'",
                r#"<script type="module">import "https://other.example/chunk.js";</script>"#,
                vec![chunk()],
                false,
            ),
        ] {
            let (policies, metas, _) = capture_csp(Some(csp), head_html, extra);
            assert_eq!(
                policies.allows(Destination::Script, &blob, None, None, false),
                allow_blob,
                "csp={csp} head={head_html}: unexpected blob decision for {metas:?}"
            );
            assert!(
                !policies.allows(Destination::Script, &remote, None, None, false),
                "csp={csp} head={head_html}: {metas:?} allowed remote script"
            );
        }
    }
}
