//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use html5ever::serialize::{SerializeOpts, serialize};
    use markup5ever_rcdom::SerializableHandle;
    use url::Url;

    use monolith::core::MonolithOptions;
    use monolith::html;
    use monolith::session::Session;
    use monolith::url::EMPTY_IMAGE_DATA_URL;

    fn serialized(dom: &markup5ever_rcdom::RcDom) -> String {
        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();
        String::from_utf8(buf).unwrap()
    }

    fn iframe_data_urls(html: &str) -> Vec<String> {
        let mut urls: Vec<String> = vec![];
        let mut rest = html;

        while let Some(start) = rest.find("<iframe src=\"") {
            rest = &rest[start + "<iframe src=\"".len()..];
            let end = rest.find('"').unwrap();
            urls.push(rest[..end].to_string());
            rest = &rest[end..];
        }

        urls
    }

    fn decoded_data_url(url: &str) -> String {
        let (_, _, data) = monolith::url::parse_data_url(&Url::parse(url).unwrap());
        String::from_utf8(data).unwrap()
    }

    #[test]
    fn linked_stylesheet_encoding() {
        let url = Url::parse("https://example.com/").unwrap();

        for (charset, bytes, expected) in [
            (
                "windows-1252",
                b"p::before{content:'caf\xe9'}".as_slice(),
                "p::before{content:\"café\"}",
            ),
            (
                "utf-8",
                "p::before{content:'café'}".as_bytes(),
                "p::before{content:\"café\"}",
            ),
            (
                "",
                "p::before{content:'café'}".as_bytes(),
                "p::before{content:\"café\"}",
            ),
            (
                "",
                b"@charset \"windows-1252\";p::before{content:'caf\xe9'}".as_slice(),
                "@charset \"UTF-8\";p::before{content:\"café\"}",
            ),
        ] {
            let asset = monolith::url::create_data_url("text/css", charset, bytes, &url, None);
            let source = format!("<link rel=\"stylesheet\" href=\"{}\">", asset);
            let dom = html::html_to_dom(&source.into_bytes(), "utf-8".to_string());
            let mut session = Session::new(None, None, MonolithOptions::default()).unwrap();

            html::walk(&mut session, &url, &dom.document);

            let nodes = html::find_nodes(&dom.document, vec!["html", "head", "link"]);
            let href = html::get_node_attr(&nodes[0], "href").unwrap();
            let (media_type, embedded_charset, data) =
                monolith::url::parse_data_url(&Url::parse(&href).unwrap());
            assert_eq!(media_type, "text/css");
            assert_eq!(embedded_charset, "utf-8");
            assert_eq!(String::from_utf8(data).unwrap(), expected);
        }
    }

    /// Finds the first data URL of the given media type in serialized markup
    /// (or in a bare attribute value) and decodes it
    fn find_data_url(markup: &str, media_type: &str) -> (String, String) {
        let start = markup
            .find(&format!("data:{}", media_type))
            .expect("no data URL found");
        let end = start + markup[start..].find('"').unwrap_or(markup.len() - start);
        let (_, charset, data) =
            monolith::url::parse_data_url(&Url::parse(&markup[start..end]).unwrap());
        (
            charset,
            String::from_utf8(data).expect("embedded data is not UTF-8"),
        )
    }

    // "p{font-family:'メイリオ'}" in Shift_JIS, without any charset declared
    const SHIFT_JIS_CSS: &[u8] = b"p{font-family:'\x83\x81\x83\x43\x83\x8a\x83\x49'}";

    #[test]
    fn linked_stylesheet_environment_encoding() {
        let url = Url::parse("https://example.com/").unwrap();
        let asset = monolith::url::create_data_url("text/css", "", SHIFT_JIS_CSS, &url, None);
        let source = format!("<link rel=\"stylesheet\" href=\"{}\">", asset);
        let dom = html::html_to_dom(&source.into_bytes(), "utf-8".to_string());
        let mut session = Session::new(None, None, MonolithOptions::default()).unwrap();
        session.environment_encoding = Some(encoding_rs::SHIFT_JIS);

        html::walk(&mut session, &url, &dom.document);

        let nodes = html::find_nodes(&dom.document, vec!["html", "head", "link"]);
        let href = html::get_node_attr(&nodes[0], "href").unwrap();
        assert_eq!(
            find_data_url(&href, "text/css"),
            (
                "utf-8".to_string(),
                "p{font-family:\"メイリオ\"}".to_string()
            )
        );
    }

    // "a='メイリオ'" in Shift_JIS
    const SHIFT_JIS_JS: &[u8] = b"a='\x83\x81\x83\x43\x83\x8a\x83\x49'";

    fn walk_script(attrs: &str, charset: &str, data: &[u8]) -> (Option<String>, String) {
        let url = Url::parse("https://example.com/").unwrap();
        let asset = monolith::url::create_data_url("text/javascript", charset, data, &url, None);
        let source = format!("<script src=\"{}\" {}></script>", asset, attrs);
        let dom = html::html_to_dom(&source.into_bytes(), "utf-8".to_string());
        let mut session = Session::new(None, None, MonolithOptions::default()).unwrap();
        session.environment_encoding = Some(encoding_rs::SHIFT_JIS);

        html::walk(&mut session, &url, &dom.document);

        let nodes = html::find_nodes(&dom.document, vec!["html", "head", "script"]);
        (html::get_node_attr(&nodes[0], "src"), serialized(&dom))
    }

    #[test]
    fn script_encoding() {
        let utf_8_js = "a='メイリオ'".as_bytes();
        let bom_js = "\u{feff}a='メイリオ'".as_bytes();
        for (attrs, charset, data) in [
            // That of the document
            ("", "", SHIFT_JIS_JS),
            // What's declared goes first
            ("", "utf-8", utf_8_js),
            ("charset=\"utf-8\"", "", utf_8_js),
            ("charset=\"utf-8\"", "shift_jis", SHIFT_JIS_JS),
            ("", "shift_jis", bom_js),
            // Modules don't care about any of that
            ("type=\"module\"", "", utf_8_js),
        ] {
            let (src, markup) = walk_script(attrs, charset, data);
            assert_eq!(src, None);
            assert!(
                markup.contains(">a='メイリオ'</script>"),
                "{attrs} {charset}: {markup}"
            );
        }
    }

    #[test]
    fn deferred_script_encoding() {
        let (src, _) = walk_script("defer", "", SHIFT_JIS_JS);
        let (_, charset, data) = monolith::url::parse_data_url(&Url::parse(&src.unwrap()).unwrap());
        assert_eq!(charset.to_ascii_lowercase(), "shift_jis");
        assert_eq!(data, SHIFT_JIS_JS);
    }

    #[test]
    fn frame_encoding() {
        let url = Url::parse("https://example.com/").unwrap();
        let css = monolith::url::create_data_url("text/css", "", SHIFT_JIS_CSS, &url, None);
        let mut frame_html: Vec<u8> = format!(
            "<html><head><meta charset=\"Shift_JIS\"><link rel=\"stylesheet\" href=\"{}\"></head><body>",
            css
        )
        .into_bytes();
        frame_html.extend_from_slice(b"\x83\x81\x83\x43\x83\x8a\x83\x49</body></html>");
        let frame = monolith::url::create_data_url("text/html", "", frame_html, &url, None);
        let source = format!("<iframe src=\"{}\"></iframe>", frame);
        let dom = html::html_to_dom(&source.into_bytes(), "utf-8".to_string());
        let mut session = Session::new(None, None, MonolithOptions::default()).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let nodes = html::find_nodes(&dom.document, vec!["html", "body", "iframe"]);
        let src = html::get_node_attr(&nodes[0], "src").unwrap();
        let (frame_charset, frame_markup) = find_data_url(&src, "text/html");
        assert_eq!(frame_charset, "utf-8");
        assert!(frame_markup.contains("<body>メイリオ</body>"));
        assert_eq!(
            find_data_url(&frame_markup, "text/css"),
            (
                "utf-8".to_string(),
                "p{font-family:\"メイリオ\"}".to_string()
            )
        );
        assert_eq!(session.environment_encoding, None);
    }

    #[test]
    fn frames_keep_files_that_are_not_html() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        let html = "<iframe src=\"doc.pdf\"></iframe><iframe src=\"notes.txt\"></iframe>\
            <iframe src=\"page2.html\"></iframe>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        for (name, data, media_type) in [
            ("doc.pdf", "%PDF", "application/pdf"),
            ("notes.txt", "a b", "text/plain"),
            ("page2.html", "hi", "text/html"),
        ] {
            session.add_asset(
                &Url::parse(&format!("https://example.com/{name}")).unwrap(),
                &data.as_bytes().to_vec(),
                media_type.to_string(),
                "".to_string(),
            );
        }

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        let output = serialized(&dom);
        let frames: Vec<String> = iframe_data_urls(&output)
            .iter()
            .map(|url| decoded_data_url(url))
            .collect();
        assert_eq!(
            frames,
            ["%PDF", "a b", "<html><head></head><body>hi</body></html>"]
        );
    }

    #[test]
    fn sources_that_only_scripts_know_about_get_left_alone() {
        let url = Url::from_file_path(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/_data_/svg/index.html"),
        )
        .unwrap();
        for remove_images in [false, true] {
            let source = "<img src=\"data:,placeholder\" data-src=\"image.svg\">".to_string();
            let dom = html::html_to_dom(&source.into_bytes(), "".to_string());
            let options = MonolithOptions {
                remove_images,
                silent: true,
                ..Default::default()
            };
            let mut session = Session::new(None, None, options).unwrap();

            html::walk(&mut session, &url, &dom.document);

            let nodes = html::find_nodes(&dom.document, vec!["html", "body", "img"]);
            assert_eq!(
                html::get_node_attr(&nodes[0], "data-src"),
                Some("image.svg".to_string())
            );
            let src = html::get_node_attr(&nodes[0], "src").unwrap();
            assert!(!src.contains("svg"), "{}", src);
        }
    }

    #[test]
    fn basic() {
        let html: &str = "<div><P></P></div>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "<html><head></head><body><div><p></p></div></body></html>"
        );
    }

    #[test]
    fn ensure_no_recursive_iframe() {
        let html = "<div><P></P><iframe src=\"\"></iframe></div>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "<html><head></head><body><div><p></p><iframe src=\"\"></iframe></div></body></html>"
        );
    }

    #[test]
    fn ensure_no_recursive_frame() {
        let html = "<frameset><frame src=\"\"></frameset>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "<html><head></head><frameset><frame src=\"\"></frameset></html>"
        );
    }

    #[test]
    fn remove_styles() {
        let html = "\
            <link rel=\"stylesheet\" href=\"main.css\">\
            <link rel=\"alternate stylesheet\" href=\"main.css\">\
            <style>html{background-color: #000;}</style>\
            <div style=\"display: none;\"></div>\
        ";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            remove_styles: true,
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "\
            <html>\
                <head>\
                    <link rel=\"stylesheet\">\
                    <link rel=\"alternate stylesheet\">\
                    <style></style>\
                </head>\
                <body>\
                    <div></div>\
                </body>\
            </html>\
            "
        );
    }

    #[test]
    fn remove_images() {
        let html = "<link rel=\"icon\" href=\"favicon.ico\">\
                    <div><img src=\"http://localhost/assets/mono_lisa.png\" /></div>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            format!(
                "<html>\
                    <head>\
                        <link rel=\"icon\">\
                    </head>\
                    <body>\
                        <div>\
                            <img src=\"{empty_image}\">\
                        </div>\
                    </body>\
                </html>",
                empty_image = EMPTY_IMAGE_DATA_URL
            )
        );
    }

    #[test]
    fn no_body_background_images() {
        let html =
            "<body background=\"no/such/image.png\" background=\"no/such/image2.png\"></body>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "<html><head></head><body></body></html>"
        );
    }

    #[test]
    fn no_frames() {
        let html = "<frameset><frame src=\"http://trackbook.com\"></frameset>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::strip_elements(&dom.document, &[], &["frame".to_string()]);
        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "\
            <html>\
                <head>\
                </head>\
                <frameset>\
                    <frame>\
                </frameset>\
            </html>\
            "
        );
    }

    #[test]
    fn no_iframes() {
        let html = "<iframe src=\"http://trackbook.com\"></iframe>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::strip_elements(&dom.document, &[], &["iframe".to_string()]);
        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "\
            <html>\
                <head></head>\
                <body>\
                    <iframe></iframe>\
                </body>\
            </html>\
            "
        );
    }

    #[test]
    fn remove_js() {
        let html = "\
            <div onClick=\"void(0)\">\
                <script src=\"http://localhost/assets/some.js\"></script>\
                <script>alert(1)</script>\
            </div>\
        ";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            remove_js: true,
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "\
            <html>\
                <head></head>\
                <body>\
                    <div>\
                        <script></script>\
                        <script></script>\
                    </div>\
                </body>\
            </html>\
            "
        );
    }

    #[test]
    fn keeps_integrity_for_unfamiliar_links() {
        let html = "<title>Has integrity</title>\
                    <link integrity=\"sha384-12345\" rel=\"something\" href=\"https://some-site.com/some-file.ext\" />";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "\
            <html>\
                <head>\
                    <title>Has integrity</title>\
                    <link integrity=\"sha384-12345\" rel=\"something\" href=\"https://some-site.com/some-file.ext\">\
                </head>\
                <body></body>\
            </html>\
            "
        );
    }

    #[test]
    fn discards_integrity_for_known_links_nojs_nocss() {
        let html = "\
            <title>No integrity</title>\
            <link integrity=\"\" rel=\"stylesheet\" href=\"data:;\"/>\
            <script integrity=\"\" src=\"some.js\"></script>\
        ";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            remove_styles: true,
            remove_js: true,
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "\
            <html>\
                <head>\
                    <title>No integrity</title>\
                    <link rel=\"stylesheet\">\
                    <script></script>\
                </head>\
                <body></body>\
            </html>\
            "
        );
    }

    #[test]
    fn discards_integrity_for_embedded_assets() {
        let html = "\
            <title>No integrity</title>\
            <link integrity=\"sha384-123\" rel=\"something\" href=\"data:;\"/>\
            <script integrity=\"sha384-456\" src=\"some.js\"></script>\
        ";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            remove_styles: true,
            remove_js: true,
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "\
            <html>\
                <head>\
                    <title>No integrity</title>\
                    <link integrity=\"sha384-123\" rel=\"something\" href=\"data:;\">\
                    <script></script>\
                </head>\
                <body>\
                </body>\
            </html>\
            "
        );
    }

    #[test]
    fn removes_unwanted_meta_tags() {
        let html = "\
            <html>\
                <head>\
                    <meta http-equiv=\"Refresh\" content=\"2\"/>\
                    <meta http-equiv=\"Location\" content=\"https://freebsd.org\"/>\
                </head>\
                <body>\
                </body>\
            </html>\
        ";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            remove_styles: true,
            remove_js: true,
            remove_images: true,
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "\
            <html>\
                <head>\
                    <meta content=\"2\">\
                    <meta content=\"https://freebsd.org\">\
                </head>\
                <body>\
                </body>\
            </html>"
        );
    }

    #[test]
    fn processes_noscript_tags() {
        let html = "\
        <html>\
            <body>\
                <noscript>\
                    <img src=\"image.png\" />\
                </noscript>\
            </body>\
        </html>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            format!(
                "\
                <html>\
                    <head>\
                    </head>\
                    <body>\
                        <noscript>\
                            <img src=\"{}\">\
                        </noscript>\
                    </body>\
                </html>",
                EMPTY_IMAGE_DATA_URL,
            )
        );
    }

    #[test]
    fn self_referencing_iframe() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        let html = "<html><body><iframe src=\"page.html\"></iframe></body></html>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &url,
            &html.as_bytes().to_vec(),
            "text/html".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        let output = serialized(&dom);
        assert!(!output.contains("page.html"), "{output}");
        assert!(output.contains("data:text/html;charset=utf-8,"), "{output}");
    }

    #[test]
    fn mutually_referencing_iframes() {
        let url_a: Url = Url::parse("https://example.com/a.html").unwrap();
        let url_b: Url = Url::parse("https://example.com/b.html").unwrap();
        let html_a = "<html><body><p>a marker</p><iframe src=\"b.html\"></iframe></body></html>";
        let html_b = "<html><body><p>b marker</p><iframe src=\"a.html\"></iframe></body></html>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &url_b,
            &html_b.as_bytes().to_vec(),
            "text/html".to_string(),
            "".to_string(),
        );
        session.add_asset(
            &url_a,
            &html_a.as_bytes().to_vec(),
            "text/html".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html_a.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url_a, &dom.document);

        let output = serialized(&dom);
        assert!(output.contains("a marker"), "{output}");
        let frames = iframe_data_urls(&output);
        assert_eq!(frames.len(), 1, "{output}");
        assert!(
            decoded_data_url(&frames[0]).contains("b marker"),
            "{output}"
        );
    }

    #[test]
    fn sibling_iframes_with_same_src_both_embed() {
        let parent_url: Url = Url::parse("https://example.com/parent.html").unwrap();
        let child_url: Url = Url::parse("https://example.com/child.html").unwrap();
        let child = "<html><body><p>child marker</p></body></html>";
        let parent = "\
            <html><body>\
                <iframe src=\"child.html\"></iframe>\
                <iframe src=\"child.html\"></iframe>\
            </body></html>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &child_url,
            &child.as_bytes().to_vec(),
            "text/html".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(parent.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &parent_url, &dom.document);

        // Expanding the same document twice in a row is not a cycle
        let output = serialized(&dom);
        let frames = iframe_data_urls(&output);
        assert_eq!(frames.len(), 2, "{output}");
        for frame in frames {
            assert!(
                decoded_data_url(&frame).contains("child marker"),
                "{output}"
            );
        }
    }

    #[test]
    fn self_referencing_svg_use() {
        let url: Url = Url::parse("https://example.com/icon.svg").unwrap();
        let svg = "\
            <svg xmlns=\"http://www.w3.org/2000/svg\">\
                <use href=\"icon.svg\"></use>\
            </svg>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &url,
            &svg.as_bytes().to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(svg.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        let output = serialized(&dom);
        assert!(!output.contains("href=\"icon.svg\""), "{output}");
    }

    #[test]
    fn mutually_referencing_svg_use() {
        let page_url: Url = Url::parse("https://example.com/page.html").unwrap();
        let url_a: Url = Url::parse("https://example.com/a.svg").unwrap();
        let url_b: Url = Url::parse("https://example.com/b.svg").unwrap();
        let svg_a = "\
            <svg xmlns=\"http://www.w3.org/2000/svg\">\
                <use href=\"b.svg\"></use>\
                <text>a marker</text>\
            </svg>";
        let svg_b = "\
            <svg xmlns=\"http://www.w3.org/2000/svg\">\
                <use href=\"a.svg\"></use>\
                <text>b marker</text>\
            </svg>";
        let page = "<html><body><svg><use href=\"a.svg\"></use></svg></body></html>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &url_b,
            &svg_b.as_bytes().to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );
        session.add_asset(
            &url_a,
            &svg_a.as_bytes().to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(page.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &page_url, &dom.document);

        let output = serialized(&dom);
        assert!(output.contains("a marker"), "{output}");
        assert!(output.contains("b marker"), "{output}");
        assert_eq!(output.matches("href=\"a.svg\"").count(), 1, "{output}");
        assert_eq!(output.matches("href=\"b.svg\"").count(), 1, "{output}");
    }

    #[test]
    fn svg_use_cycle_in_subdirectory_does_not_hang() {
        let page_url: Url = Url::parse("https://example.com/index.html").unwrap();
        let icon_url: Url = Url::parse("https://example.com/sub/icon.svg").unwrap();
        let icon = "\
            <svg xmlns=\"http://www.w3.org/2000/svg\">\
                <use href=\"icon.svg\"></use>\
                <text>icon marker</text>\
            </svg>";
        let page = "<html><body><svg><use href=\"sub/icon.svg\"></use></svg></body></html>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &icon_url,
            &icon.as_bytes().to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(page.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &page_url, &dom.document);

        // The SVG contents are relative to where the SVG is, so the self reference resolves
        // to the SVG itself and gets cut off
        let output = serialized(&dom);
        assert!(output.contains("icon marker"), "{output}");
        assert_eq!(output.matches("icon marker").count(), 1, "{output}");
        assert!(!output.contains("href=\"icon.svg\""), "{output}");
        // The self reference would resolve here if it were taken to be relative to the page
        assert!(!output.contains("https://example.com/icon.svg"), "{output}");
    }

    #[test]
    fn svg_use_with_both_hrefs_embeds_once() {
        let page_url: Url = Url::parse("https://example.com/page.html").unwrap();
        let icon_url: Url = Url::parse("https://example.com/icon.svg").unwrap();
        let icon = "\
            <svg xmlns=\"http://www.w3.org/2000/svg\">\
                <symbol id=\"sym\"><text>symbol marker</text></symbol>\
            </svg>";
        let page = "\
            <html><body>\
                <svg><use href=\"icon.svg#sym\" xlink:href=\"icon.svg#sym\"></use></svg>\
            </body></html>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &icon_url,
            &icon.as_bytes().to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(page.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &page_url, &dom.document);

        // Both attributes point at the same symbol, it only gets brought in once
        let output = serialized(&dom);
        assert_eq!(output.matches("symbol marker").count(), 1, "{output}");
        assert_eq!(output.matches("href=\"#sym\"").count(), 2, "{output}");
        assert!(!output.contains("icon.svg"), "{output}");
    }

    #[test]
    fn form_submission_urls_become_absolute() {
        let page_url: Url = Url::parse("https://example.com/shop/cart.html").unwrap();
        let page = "\
            <html><body>\
                <form action=\"update\">\
                    <button formaction=\"/checkout\">Buy</button>\
                    <input type=\"submit\" formaction=\"save?later=1\">\
                    <button formaction=\"https://pay.example.com/\">Pay</button>\
                    <button name=\"plain\">Update</button>\
                </form>\
            </body></html>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();

        let dom = html::html_to_dom(page.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &page_url, &dom.document);

        assert_eq!(
            serialized(&dom),
            "\
            <html><head></head><body>\
                <form action=\"https://example.com/shop/update\">\
                    <button formaction=\"https://example.com/checkout\">Buy</button>\
                    <input type=\"submit\" formaction=\"https://example.com/shop/save?later=1\">\
                    <button formaction=\"https://pay.example.com/\">Pay</button>\
                    <button name=\"plain\">Update</button>\
                </form>\
            </body></html>"
        );
    }

    #[test]
    fn form_javascript_actions_are_neutralized_when_js_removed() {
        let page_url: Url = Url::parse("https://example.com/shop/cart.html").unwrap();
        let page = "\
            <html><body>\
                <form action=\"javascript:alert(1)\">\
                    <button formaction=\"JavaScript:buy()\">Buy</button>\
                    <input type=\"submit\" formaction=\" javascript:save()\">\
                </form>\
            </body></html>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                remove_js: true,
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();

        let dom = html::html_to_dom(page.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &page_url, &dom.document);

        assert_eq!(
            serialized(&dom),
            "\
            <html><head></head><body>\
                <form action=\"javascript:;\">\
                    <button formaction=\"javascript:;\">Buy</button>\
                    <input type=\"submit\" formaction=\"javascript:;\">\
                </form>\
            </body></html>"
        );
    }

    #[test]
    fn attribute_selectors_match_what_formaction_had() {
        let page_url: Url = Url::parse("https://example.com/shop/cart.html").unwrap();
        let page = "\
            <style>[formaction=\"/checkout\"] { color: green }</style>\
            <form><button formaction=\"/checkout\">Buy</button></form>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();

        let dom = html::html_to_dom(page.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &page_url, &dom.document);

        let output = serialized(&dom);
        assert!(
            output.contains(":is([formaction=\"/checkout\"], [data-monolith-matches~=\"0\"])"),
            "{output}"
        );
        assert!(
            output.contains(
                "<button formaction=\"https://example.com/checkout\" data-monolith-matches=\"0\">"
            ),
            "{output}"
        );
    }

    #[test]
    fn svg_use_brings_in_whole_element() {
        let page_url: Url = Url::parse("https://example.com/page.html").unwrap();
        let sprite_url: Url = Url::parse("https://example.com/sprite.svg").unwrap();
        let sprite = "\
            <svg xmlns=\"http://www.w3.org/2000/svg\" id=\"root\">\
                <symbol id=\"sym\" viewBox=\"0 0 512 512\" fill=\"red\"><path d=\"M0 0\"/></symbol>\
                <defs><g id=\"group\"><circle r=\"5\"/></g></defs>\
                <g><symbol id=\"nested\" viewBox=\"0 0 24 24\"><rect/></symbol></g>\
            </svg>";

        for (id, expected) in [
            (
                "sym",
                "<symbol id=\"sym\" viewBox=\"0 0 512 512\" fill=\"red\"><path d=\"M0 0\"></path></symbol>",
            ),
            ("group", "<g id=\"group\"><circle r=\"5\"></circle></g>"),
            (
                "nested",
                "<symbol id=\"nested\" viewBox=\"0 0 24 24\"><rect></rect></symbol>",
            ),
        ] {
            let page = format!("<svg><use href=\"sprite.svg#{id}\"></use></svg>");
            let mut session: Session = Session::new(
                None,
                None,
                MonolithOptions {
                    silent: true,
                    ..Default::default()
                },
            )
            .unwrap();
            session.add_asset(
                &sprite_url,
                &sprite.as_bytes().to_vec(),
                "image/svg+xml".to_string(),
                "".to_string(),
            );

            let dom = html::html_to_dom(page.as_bytes(), "utf-8".to_string());
            html::walk(&mut session, &page_url, &dom.document);

            let output = serialized(&dom);
            assert!(
                output.contains(&format!("<svg><use href=\"#{id}\">{expected}</use></svg>")),
                "{output}"
            );
        }
    }

    #[test]
    fn svg_use_brings_in_what_element_refers_to() {
        let page_url: Url = Url::parse("https://example.com/page.html").unwrap();
        let sprite_url: Url = Url::parse("https://example.com/img/sprite.svg").unwrap();
        let sprite = "\
            <svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">\
                <defs>\
                    <linearGradient id=\"stops\"><stop offset=\"0\"/></linearGradient>\
                    <linearGradient id=\"paint\" xlink:href=\"#stops\"/>\
                    <clipPath id=\"clip\"><rect/></clipPath>\
                    <path id=\"unrelated\"/>\
                </defs>\
                <path id=\"part\" d=\"M0 0\"/>\
                <symbol id=\"nested\"><use href=\"#part\"/></symbol>\
                <symbol id=\"painted\"><rect fill=\"url(#paint)\"/></symbol>\
                <symbol id=\"clipped\"><g style=\"clip-path: url('#clip')\"/></symbol>\
                <symbol id=\"upper\"><rect fill=\"URL( '#paint' )\"/></symbol>\
                <symbol id=\"inner\"><mask id=\"m\"/><g mask=\"url(#m)\"/></symbol>\
                <symbol id=\"loop\"><use href=\"#loop\"/><use href=\"#gone\"/></symbol>\
                <symbol id=\"picture\"><image href=\"dot.png\"/><use href=\"#part\"/></symbol>\
            </svg>";

        for (id, expected) in [
            (
                "nested",
                "<symbol id=\"nested\"><use href=\"#part\"></use></symbol>\
                 <path id=\"part\" d=\"M0 0\"></path>",
            ),
            (
                "painted",
                "<symbol id=\"painted\"><rect fill=\"url(#paint)\"></rect></symbol>\
                 <linearGradient id=\"paint\" xlink:href=\"#stops\"></linearGradient>\
                 <linearGradient id=\"stops\"><stop offset=\"0\"></stop></linearGradient>",
            ),
            (
                "clipped",
                "<symbol id=\"clipped\"><g style=\"clip-path: url(&quot;#clip&quot;)\"></g></symbol>\
                 <clipPath id=\"clip\"><rect></rect></clipPath>",
            ),
            (
                "upper",
                "<symbol id=\"upper\"><rect fill=\"URL( '#paint' )\"></rect></symbol>\
                 <linearGradient id=\"paint\" xlink:href=\"#stops\"></linearGradient>\
                 <linearGradient id=\"stops\"><stop offset=\"0\"></stop></linearGradient>",
            ),
            (
                "inner",
                "<symbol id=\"inner\"><mask id=\"m\"></mask><g mask=\"url(#m)\"></g></symbol>",
            ),
            (
                "loop",
                "<symbol id=\"loop\"><use href=\"#loop\"></use><use href=\"#gone\"></use></symbol>",
            ),
            (
                "picture",
                "<symbol id=\"picture\"><image href=\"data:image/png,dot\"></image>\
                 <use href=\"#part\"></use></symbol><path id=\"part\" d=\"M0 0\"></path>",
            ),
        ] {
            let page = format!("<svg><use href=\"img/sprite.svg#{id}\"></use><g></g></svg>");
            let mut session: Session = Session::new(
                None,
                None,
                MonolithOptions {
                    silent: true,
                    ..Default::default()
                },
            )
            .unwrap();
            session.add_asset(
                &sprite_url,
                &sprite.as_bytes().to_vec(),
                "image/svg+xml".to_string(),
                "".to_string(),
            );
            session.add_asset(
                &Url::parse("https://example.com/img/dot.png").unwrap(),
                &b"dot".to_vec(),
                "image/png".to_string(),
                "".to_string(),
            );

            let dom = html::html_to_dom(page.as_bytes(), "utf-8".to_string());
            html::walk(&mut session, &page_url, &dom.document);

            // Browsers don't apply gradients and such that are within USE elements
            let output = serialized(&dom);
            assert!(
                output.contains(&format!(
                    "<svg><use href=\"#{id}\"></use><defs>{expected}</defs><g></g></svg>"
                )),
                "{output}"
            );
        }
    }

    #[test]
    fn svg_use_clears_unmatched_fragment() {
        let page_url: Url = Url::parse("https://example.com/page.html").unwrap();
        let sprite_url: Url = Url::parse("https://example.com/sprite.svg").unwrap();
        let sprite = "<svg xmlns=\"http://www.w3.org/2000/svg\"><symbol id=\"sym\"></symbol></svg>";
        let page = "\
            <svg><use href=\"sprite.svg#missing\" xlink:href=\"sprite.svg#missing\"></use></svg>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &sprite_url,
            &sprite.as_bytes().to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(page.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &page_url, &dom.document);

        let output = serialized(&dom);
        assert!(output.contains("<svg><use></use></svg>"), "{output}");
        assert!(!output.contains("missing"), "{output}");
    }

    #[test]
    fn preserves_script_type_json() {
        let html = "<script id=\"data\" type=\"application/json\">{\"mono\":\"lith\"}</script>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            buf.iter().map(|&c| c as char).collect::<String>(),
            "\
            <html>\
                <head>\
                    <script id=\"data\" type=\"application/json\">{\"mono\":\"lith\"}</script>\
                </head>\
                <body>\
                </body>\
            </html>"
        );
    }

    #[test]
    fn contents_of_scripts_that_have_a_source_do_not_start_to_run() {
        let url: Url = Url::parse("https://example.com/").unwrap();
        for (html, expected) in [
            // Scripts can read their own contents, those have to stay
            (
                "<script src=\"data:text/javascript,go()\">{\"a\":1}</script>",
                "<script src=\"data:text/javascript,go()\">{\"a\":1}</script>",
            ),
            (
                "<script src=\"data:text/javascript,go()\"> </script>",
                "<script> go()</script>",
            ),
            // Not embedded
            (
                "<script src=\"file:///a.js\">fallback()</script>",
                "<script></script>",
            ),
            // Not allowed by the policy
            (
                "<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'self'\">\
                <script src=\"https://example.org/a.js\">fallback()</script>",
                "<script></script>",
            ),
            // Contents of data blocks can't run
            (
                "<script type=\"text/x-template\" src=\"file:///a\"><b></b></script>",
                "<script type=\"text/x-template\"><b></b></script>",
            ),
        ] {
            let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
            let options = MonolithOptions {
                silent: true,
                ..Default::default()
            };
            let mut session = Session::new(None, None, options).unwrap();
            html::walk(&mut session, &url, &dom.document);
            let output = serialized(&dom);

            assert!(output.contains(expected), "{output}");
        }
    }

    #[test]
    fn remove_js_from_srcdoc() {
        let html = "<iframe src=\"other.html\" srcdoc=\"\
                <p onclick='void(0)'>a</p><script>alert(1)</script>\
                <iframe srcdoc='&lt;script>alert(2)&lt;/script>'></iframe>\
            \"></iframe>";
        let dom = html::html_to_dom(html.as_bytes(), "".to_string());
        let url: Url = Url::parse("http://localhost").unwrap();

        let options = MonolithOptions {
            remove_js: true,
            silent: true,
            ..Default::default()
        };

        let mut session: Session = Session::new(None, None, options).unwrap();

        html::walk(&mut session, &url, &dom.document);

        let mut buf: Vec<u8> = Vec::new();
        serialize(
            &mut buf,
            &SerializableHandle::from(dom.document.clone()),
            SerializeOpts::default(),
        )
        .unwrap();

        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "<html><head></head><body>\
                <iframe srcdoc=\"\
                    &lt;html&gt;&lt;head&gt;&lt;/head&gt;&lt;body&gt;\
                    &lt;p&gt;a&lt;/p&gt;&lt;script&gt;&lt;/script&gt;\
                    &lt;iframe srcdoc=&quot;\
                        &amp;lt;html&amp;gt;&amp;lt;head&amp;gt;\
                        &amp;lt;script&amp;gt;&amp;lt;/script&amp;gt;\
                        &amp;lt;/head&amp;gt;&amp;lt;body&amp;gt;\
                        &amp;lt;/body&amp;gt;&amp;lt;/html&amp;gt;\
                    &quot; sandbox=&quot;allow-forms&quot;&gt;&lt;/iframe&gt;\
                    &lt;/body&gt;&lt;/html&gt;\
                \" sandbox=\"allow-forms\"></iframe>\
            </body></html>"
        );
    }

    #[test]
    fn object_and_embed_media_become_data_urls() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        let html = "<object data=\"doc.pdf\" type=\"application/pdf\"></object>\
            <embed src=\"doc.pdf\" type=\"application/pdf\">";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &Url::parse("https://example.com/doc.pdf").unwrap(),
            &b"%PDF".to_vec(),
            "application/pdf".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        let output = serialized(&dom);
        assert!(
            output.contains("<object data=\"data:application/pdf,%25PDF\""),
            "{output}"
        );
        assert!(
            output.contains("<embed src=\"data:application/pdf,%25PDF\""),
            "{output}"
        );
    }

    #[test]
    fn tracks_become_data_urls() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        let html = "<video src=\"data:video/mp4,\">\
            <track kind=\"subtitles\" src=\"subtitles.vtt\" srclang=\"en\"><track src=\"\"></video>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &Url::parse("https://example.com/subtitles.vtt").unwrap(),
            &b"WEBVTT".to_vec(),
            "text/vtt".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        let output = serialized(&dom);
        assert!(
            output.contains(
                "<track kind=\"subtitles\" src=\"data:text/vtt,WEBVTT\" srclang=\"en\"><track src=\"\">"
            ),
            "{output}"
        );
    }

    #[test]
    fn embeds_images_of_svg_filters() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        let html = "<svg><filter id=\"f\"><feImage href=\"dot.png\"/>\
            <feImage xlink:href=\"dot.png\"/><feImage href=\" #dot\"/></filter></svg>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &Url::parse("https://example.com/dot.png").unwrap(),
            &b"dot".to_vec(),
            "image/png".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        let output = serialized(&dom);
        assert!(
            output.contains(
                "<feImage href=\"data:image/png,dot\"></feImage>\
                 <feImage xlink:href=\"data:image/png,dot\"></feImage>\
                 <feImage href=\" #dot\"></feImage>"
            ),
            "{output}"
        );
    }

    #[test]
    fn embeds_and_removes_scripts_of_svg() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        let html = "<svg><script href=\"a.js\"></script>\
            <script xlink:href=\"a.js\"></script>\
            <script href=\"a.js\" onload=\"b()\"></script>\
            <script>c()</script></svg>\
            <script href=\"a.js\">d()</script>";
        for (remove_js, expected) in [
            (
                false,
                "<svg><script>if (1 &lt; 2) a()</script>\
                 <script>if (1 &lt; 2) a()</script>\
                 <script href=\"data:text/javascript,if (1 %3C 2) a()\" onload=\"b()\"></script>\
                 <script>c()</script></svg>\
                 <script href=\"a.js\">d()</script>",
            ),
            (
                true,
                "<svg><script></script><script></script><script></script><script></script></svg>\
                 <script href=\"a.js\"></script>",
            ),
        ] {
            let mut session: Session = Session::new(
                None,
                None,
                MonolithOptions {
                    remove_js,
                    silent: true,
                    ..Default::default()
                },
            )
            .unwrap();
            session.add_asset(
                &Url::parse("https://example.com/a.js").unwrap(),
                &b"if (1 < 2) a()".to_vec(),
                "text/javascript".to_string(),
                "".to_string(),
            );

            let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
            html::walk(&mut session, &url, &dom.document);

            let output = serialized(&dom);
            assert!(output.contains(expected), "{output}");
        }
    }

    #[test]
    fn prefers_href_over_xlink_href() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        for name in ["old", "new"] {
            session.add_asset(
                &url.join(&format!("{name}.png")).unwrap(),
                &name.as_bytes().to_vec(),
                "image/png".to_string(),
                "".to_string(),
            );
            session.add_asset(
                &url.join(&format!("{name}.svg")).unwrap(),
                &format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\"><g id=\"s\"><text>{name}</text></g></svg>"
                )
                .into_bytes(),
                "image/svg+xml".to_string(),
                "".to_string(),
            );
        }

        // Browsers ignore xlink:href of elements that have href, no matter which one goes first
        for (html, expected) in [
            (
                "<svg><image xlink:href=\"old.png\" href=\"new.png\"/></svg>",
                "href=\"data:image/png,new\"",
            ),
            (
                "<svg><image href=\"new.png\" xlink:href=\"old.png\"/></svg>",
                "href=\"data:image/png,new\"",
            ),
            (
                "<svg><filter><feImage xlink:href=\"old.png\" href=\"new.png\"/></filter></svg>",
                "href=\"data:image/png,new\"",
            ),
            (
                "<svg><use xlink:href=\"old.svg#s\" href=\"new.svg#s\"/></svg>",
                "<text>new</text>",
            ),
            (
                "<svg><a xlink:href=\"old.html\" href=\"new.html\"></a></svg>",
                "href=\"https://example.com/new.html\"",
            ),
        ] {
            let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
            html::walk(&mut session, &url, &dom.document);

            let output = serialized(&dom);
            assert!(output.contains(expected), "{html} became {output}");
            assert!(!output.contains("old"), "{html} became {output}");
        }
    }

    #[test]
    fn turns_preloaded_stylesheets_into_stylesheets() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        for (html, expected) in [
            (
                "<link rel=\"preload\" href=\"a.css\" as=\"style\" media=\"screen\" \
                 onload=\"this.onload=null;this.rel='stylesheet'\">",
                "<link rel=\"stylesheet\" href=\"data:text/css;charset=utf-8,p{}\" media=\"screen\">",
            ),
            // Something else is going to use it
            (
                "<link rel=\"preload\" href=\"a.css\" as=\"style\">",
                "<link href=\"a.css\" as=\"style\">",
            ),
            // Browsers don't run the handler
            (
                "<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'self'\">\
                 <link rel=\"preload\" href=\"a.css\" as=\"style\" \
                 onload=\"this.rel='stylesheet'\">",
                "<link href=\"a.css\" as=\"style\">",
            ),
        ] {
            let mut session: Session = Session::new(
                None,
                None,
                MonolithOptions {
                    silent: true,
                    ..Default::default()
                },
            )
            .unwrap();
            session.add_asset(
                &Url::parse("https://example.com/a.css").unwrap(),
                &b"p{}".to_vec(),
                "text/css".to_string(),
                "".to_string(),
            );

            let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
            html::walk(&mut session, &url, &dom.document);

            let output = serialized(&dom);
            assert!(output.contains(expected), "{output}");
        }
    }

    #[test]
    fn applies_media_set_by_onload_when_removing_scripts() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        for (csp, onload, remove_js, expected) in [
            (
                "",
                "this.onload=null;this.media='all'",
                true,
                "media=\"all\">",
            ),
            ("", "if(media!='all')media='all'", true, "media=\"all\">"),
            (
                "",
                "this.media = 'screen and (min-width: 1px)'",
                true,
                "media=\"screen and (min-width: 1px)\">",
            ),
            // Does something else
            (
                "",
                "if(this.media=='print')loaded()",
                true,
                "media=\"print\">",
            ),
            (
                "",
                "multimedia='x';this.media='all'",
                true,
                "media=\"all\">",
            ),
            ("", "multimedia='x'", true, "media=\"print\">"),
            // Browsers don't run the handler
            (
                "script-src 'self'",
                "this.media='all'",
                true,
                "media=\"print\">",
            ),
            // The handler is still there to do it
            (
                "",
                "this.media='all'",
                false,
                "media=\"print\" onload=\"this.media='all'\">",
            ),
        ] {
            let html = format!(
                "<meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
                 <link rel=\"stylesheet\" href=\"a.css\" media=\"print\" onload=\"{onload}\">"
            );
            let mut session: Session = Session::new(
                None,
                None,
                MonolithOptions {
                    remove_js,
                    silent: true,
                    ..Default::default()
                },
            )
            .unwrap();
            session.add_asset(
                &Url::parse("https://example.com/a.css").unwrap(),
                &b"p{}".to_vec(),
                "text/css".to_string(),
                "".to_string(),
            );

            let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
            html::walk(&mut session, &url, &dom.document);

            let output = serialized(&dom);
            assert!(output.contains(&format!("p{{}}\" {expected}")), "{output}");
        }
    }

    #[test]
    fn frames_keep_doctype_identifiers() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        let doctype = "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\">";
        let frame_html = format!("{doctype}<html><head></head><body>hi</body></html>");
        let html = format!(
            "<iframe src=\"old.html\"></iframe>\
             <iframe srcdoc=\"{}\"></iframe>",
            frame_html.replace('"', "&quot;")
        );
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &Url::parse("https://example.com/old.html").unwrap(),
            &frame_html.as_bytes().to_vec(),
            "text/html".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        let output = serialized(&dom);
        let frames: Vec<String> = iframe_data_urls(&output)
            .iter()
            .map(|url| decoded_data_url(url))
            .collect();
        assert_eq!(frames, [frame_html]);
        assert!(
            output.contains(
                "srcdoc=\"&lt;!DOCTYPE html PUBLIC &quot;-//W3C//DTD HTML 4.01 Transitional//EN&quot;&gt;"
            ),
            "{output}"
        );
    }

    #[test]
    fn attribute_selectors_match_what_attributes_had() {
        let url: Url = Url::parse("https://example.com/page.html").unwrap();
        // Stylesheets can come after what they apply to
        let html = "<img src=\"/img/logo.svg\"><a href=\"/docs/\">Docs</a>\
            <style>\
                img[src$=\"logo.svg\"] { outline: 4px solid red }\
                img[src^=\"data:\"] { border: 5px solid }\
                a[href^=\"/docs\"] { color: red }\
            </style>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &Url::parse("https://example.com/img/logo.svg").unwrap(),
            &b"<svg/>".to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        assert_eq!(
            serialized(&dom),
            "<html><head></head><body>\
                <img src=\"data:image/svg+xml,%3Csvg/%3E\" data-monolith-matches=\"0\">\
                <a href=\"https://example.com/docs/\" data-monolith-matches=\"2\">Docs</a>\
                <style>\
                    img:is([src$=\"logo.svg\"], [data-monolith-matches~=\"0\"]) \
                    { outline: 4px solid red }\
                    img:is([src^=\"data:\"], [data-monolith-matches~=\"1\"]) \
                    { border: 5px solid }\
                    a:is([href^=\"/docs\"], [data-monolith-matches~=\"2\"]) { color: red }\
                </style>\
            </body></html>"
        );
    }

    #[test]
    fn attribute_selectors_operators_and_flags() {
        let url: Url = Url::parse("https://example.com/").unwrap();

        for (selector, href, matches) in [
            ("[href=\"/a.pdf\"]", "/a.pdf", true),
            ("[href=\"/a.pdf\"]", "/b/a.pdf", false),
            ("[href~=\"b\"]", "a b c", true),
            ("[href~=\"b c\"]", "a b c", false),
            ("[href~=\"\"]", "a b c", false),
            ("[href|=\"en\"]", "en-US", true),
            ("[href|=\"en\"]", "english", false),
            ("[href|=\"\"]", "en-US", false),
            ("[href|=\"\"]", "-en", true),
            ("[href^=\"/docs\"]", "/docs/a", true),
            ("[href^=\"\"]", "/docs/a", false),
            ("[href$=\".PDF\" i]", "/a.pdf", true),
            ("[href$=\".PDF\"]", "/a.pdf", false),
            ("[href$=\".PDF\" s]", "/a.pdf", false),
            ("[HREF*=docs]", "/a/docs/b", true),
            ("[href*=\"\"]", "/a/docs/b", false),
        ] {
            let html = format!("<style>a{} {{}}</style><a href=\"{}\"></a>", selector, href);
            let mut session: Session = Session::new(
                None,
                None,
                MonolithOptions {
                    silent: true,
                    ..Default::default()
                },
            )
            .unwrap();

            let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
            html::walk(&mut session, &url, &dom.document);

            let output = serialized(&dom);
            assert!(
                output.contains(&format!(
                    "<style>a:is({}, [data-monolith-matches~=\"0\"]) {{}}</style>",
                    selector
                )),
                "{output}"
            );
            assert_eq!(
                output.contains("data-monolith-matches=\"0\"></a>"),
                matches,
                "{selector} on {href}: {output}"
            );
        }
    }

    #[test]
    fn attribute_selectors_keep_matching_what_comes_later() {
        let url: Url = Url::parse("https://example.com/").unwrap();
        let html = "<style>[style*=\"fill\"] {}</style><svg><use href=\"pic.svg\"></use></svg>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &Url::parse("https://example.com/pic.svg").unwrap(),
            &b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect style=\"fill: blue\"/></svg>"
                .to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        // What USE elements bring in (and what scripts add) gets no number, it still has what
        // the selector tests
        let output = serialized(&dom);
        assert!(
            output.contains("<style>:is([style*=\"fill\"], [data-monolith-matches~=\"0\"]) {}"),
            "{output}"
        );
        assert!(
            output.contains("<use href=\"pic.svg\"><rect style=\"fill: blue\"></rect></use>"),
            "{output}"
        );
    }

    #[test]
    fn attribute_selectors_in_what_use_elements_bring_in() {
        let url: Url = Url::parse("https://example.com/").unwrap();
        let html = "<svg><use href=\"sprite.svg#i\"></use></svg>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &Url::parse("https://example.com/sprite.svg").unwrap(),
            &b"<svg xmlns=\"http://www.w3.org/2000/svg\"><defs><symbol id=\"i\">\
                <style>image[href$=\"logo.svg\"] {}</style><image href=\"logo.svg\"/>\
            </symbol></defs></svg>"
                .to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );
        session.add_asset(
            &Url::parse("https://example.com/logo.svg").unwrap(),
            &b"<svg/>".to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        let output = serialized(&dom);
        assert!(
            output.contains(
                "<image href=\"data:image/svg+xml,%3Csvg/%3E\" data-monolith-matches=\"0\">"
            ),
            "{output}"
        );
    }

    #[test]
    fn attribute_names_are_case_sensitive_on_svg_elements() {
        let url: Url = Url::parse("https://example.com/").unwrap();
        let html =
            "<style>a[HREF=\"/x\"] {}</style><a href=\"/x\"></a><svg><a href=\"/x\"></a></svg>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        assert_eq!(
            serialized(&dom),
            "<html><head><style>a:is([HREF=\"/x\"], [data-monolith-matches~=\"0\"]) {}</style>\
            </head><body>\
                <a href=\"https://example.com/x\" data-monolith-matches=\"0\"></a>\
                <svg><a href=\"https://example.com/x\"></a></svg>\
            </body></html>"
        );
    }

    #[test]
    fn attributes_that_stay_the_same_get_no_numbers() {
        let url: Url = Url::parse("https://example.com/").unwrap();
        let html = "<style>a[href=\"#one\"] {}</style><a href=\"#one\"></a>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        // The selector itself keeps matching, even once scripts change what's in there
        assert_eq!(
            serialized(&dom),
            "<html><head>\
                <style>a:is([href=\"#one\"], [data-monolith-matches~=\"0\"]) {}</style>\
            </head><body><a href=\"#one\"></a></body></html>"
        );
    }

    #[test]
    fn attribute_selectors_stay_the_same_when_saved_again() {
        let url: Url = Url::parse("https://example.com/").unwrap();
        let html = "<style>img[src$=\"logo.svg\"] {} a[href^=\"/docs\"] {}</style>\
            <img src=\"/logo.svg\"><a href=\"/docs/\"></a>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &Url::parse("https://example.com/logo.svg").unwrap(),
            &b"<svg/>".to_vec(),
            "image/svg+xml".to_string(),
            "".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);
        let saved = serialized(&dom);

        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        let dom = html::html_to_dom(saved.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        assert_eq!(serialized(&dom), saved);
        assert!(
            saved.contains(
                "<style>img:is([src$=\"logo.svg\"], [data-monolith-matches~=\"0\"]) {} \
                a:is([href^=\"/docs\"], [data-monolith-matches~=\"1\"]) {}</style>"
            ),
            "{saved}"
        );
    }

    #[test]
    fn style_attributes_have_no_selectors_to_rewrite() {
        let url: Url = Url::parse("https://example.com/").unwrap();
        let html = "<a href=\"/docs\" style='quotes: [href^=\"/docs\"]'></a>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        assert_eq!(
            serialized(&dom),
            "<html><head></head><body>\
                <a href=\"https://example.com/docs\" style=\"quotes: [href^=&quot;/docs&quot;]\">\
                </a>\
            </body></html>"
        );
    }

    #[test]
    fn attribute_selectors_in_frames_srcdoc_noscript_and_shadow_roots() {
        let url: Url = Url::parse("https://example.com/").unwrap();
        let html = "<style>a[href$=\"/a\"] {}</style>\
            <iframe src=\"frame.html\"></iframe>\
            <iframe srcdoc=\"<style>a[href^='/b'] {}</style><a href='/b'></a>\"></iframe>\
            <noscript><a href=\"/a\"></a></noscript>\
            <div><template shadowrootmode=\"open\">\
                <style>a[href^=\"/c\"] {}</style><a href=\"/c\"></a>\
            </template></div>";
        let mut session: Session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &Url::parse("https://example.com/frame.html").unwrap(),
            &b"<style>a[href^=\"/d\"] {}</style><a href=\"/d\"></a><a href=\"/a\"></a>".to_vec(),
            "text/html".to_string(),
            "utf-8".to_string(),
        );

        let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
        html::walk(&mut session, &url, &dom.document);

        let output = serialized(&dom);
        // Selectors of frames are numbered on their own, and only apply to what's in them
        let frame = decoded_data_url(&iframe_data_urls(&output)[0]);
        assert!(
            frame.contains("<a href=\"https://example.com/d\" data-monolith-matches=\"0\">"),
            "{frame}"
        );
        assert!(
            frame.contains("<a href=\"https://example.com/a\"></a>"),
            "{frame}"
        );
        assert!(
            output.contains(
                "&lt;a href=&quot;https://example.com/b&quot; \
                data-monolith-matches=&quot;0&quot;&gt;"
            ),
            "{output}"
        );
        assert!(
            output.contains(
                "<noscript><a href=\"https://example.com/a\" data-monolith-matches=\"0\">"
            ),
            "{output}"
        );
        assert!(
            output.contains("<a href=\"https://example.com/c\" data-monolith-matches=\"1\">"),
            "{output}"
        );
    }

    #[test]
    fn embeds_table_background_attributes() {
        let url = Url::parse("https://example.com/").unwrap();

        for remove_images in [false, true] {
            let mut session = Session::new(
                None,
                None,
                MonolithOptions {
                    remove_images,
                    silent: true,
                    ..Default::default()
                },
            )
            .unwrap();
            session.add_asset(
                &url.join("bg.gif").unwrap(),
                &b"GIF89a".to_vec(),
                "image/gif".to_string(),
                "".to_string(),
            );

            let html = "<table background=\"bg.gif\">\
                <thead background=\"bg.gif\"><tr><th background=\"bg.gif\"></th></tr></thead>\
                <tbody background=\"bg.gif\"><tr background=\"bg.gif\">\
                <td background=\"bg.gif\"></td><td background=\"\"></td></tr></tbody>\
                <tfoot background=\"bg.gif\"></tfoot></table>";
            let dom = html::html_to_dom(html.as_bytes(), "utf-8".to_string());
            html::walk(&mut session, &url, &dom.document);

            let output = serialized(&dom);
            let embedded = output
                .matches("background=\"data:image/gif,GIF89a\"")
                .count();
            assert_eq!(embedded, if remove_images { 0 } else { 7 }, "{output}");
            assert_eq!(output.matches("background=").count(), embedded, "{output}");
        }
    }
}
