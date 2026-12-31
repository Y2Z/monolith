//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::core::{
        MonolithOptions, MonolithOutputFormat, create_monolithic_document_from_data,
    };
    use monolith::html::{deduplicate_css_images, html_to_dom, serialize_document};
    use monolith::mhtml::parse_mhtml;
    use monolith::session::Session;
    use monolith::url::Url;

    fn sample_data_url(tag: &str) -> String {
        format!("data:image/png,{}{}", tag, "A".repeat(70))
    }

    fn run_html(html: &str, assets: &[(&str, &str, &[u8])]) -> String {
        let base = Url::parse("https://example.com/page.html").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        for (path, media_type, body) in assets {
            session.add_asset(
                &base.join(path).unwrap(),
                &body.to_vec(),
                (*media_type).to_string(),
                String::new(),
            );
        }
        session.go_offline();

        let doc = create_monolithic_document_from_data(
            session,
            html.as_bytes().to_vec(),
            Some("utf-8".to_string()),
            Some(base.to_string()),
        )
        .unwrap();
        String::from_utf8(doc.data).unwrap()
    }

    #[test]
    fn hoists_repeated_css_images_across_stylesheets_and_inline_styles() {
        let sprite = vec![b'S'; 80];
        let once = vec![b'O'; 80];
        let stylesheet = b".a{background-image:url(sprite.png)}\
            .b{background:no-repeat url('sprite.png') 0 32px}\
            .only-once{background-image:url(once.png)}";

        let html = "<html><head>\
            <link rel=\"stylesheet\" href=\"app.css\">\
            <style>@media screen{.c{mask-image:url(sprite.png)}}</style>\
            </head><body>\
            <div style=\"background: url('sprite.png') center\"></div>\
            </body></html>";

        let output = run_html(
            html,
            &[
                ("app.css", "text/css", stylesheet),
                ("sprite.png", "image/png", &sprite),
                ("once.png", "image/png", &once),
            ],
        );

        let sprite_data = format!("data:image/png,{}", "S".repeat(80));
        let once_data = format!("data:image/png,{}", "O".repeat(80));

        // Repeated sprite is stored once in :root and referenced via var(--monolith-0)
        let expected_root = format!(
            "<style>:root{{--monolith-0:url(\"{}\");}}</style>",
            sprite_data
        );
        assert_eq!(output.matches(&sprite_data).count(), 1, "{output}");
        assert!(output.contains(&expected_root), "{output}");
        assert!(
            output.contains(".a{background-image:var(--monolith-0)}"),
            "{output}"
        );
        assert!(
            output.contains(".b{background:no-repeat var(--monolith-0) 0 32px}"),
            "{output}"
        );
        assert!(
            output.contains("@media screen{.c{mask-image:var(--monolith-0)}}"),
            "{output}"
        );
        assert!(
            output.contains("style=\"background: var(--monolith-0) center\""),
            "{output}"
        );

        // Single-use image stays inline without a CSS variable
        let expected_once = format!(".only-once{{background-image:url(\"{}\")}}", once_data);
        assert_eq!(output.matches(&once_data).count(), 1, "{output}");
        assert!(!output.contains("--monolith-1"), "{output}");
        assert!(output.contains(&expected_once), "{output}");
    }

    #[test]
    fn keeps_distinct_svg_fragments_separate() {
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='64' height='64'>\
            <rect width='64' height='64' fill='red'/></svg>";
        let html = "<html><head><style>\
            .h1{background-image:url(icons.svg#home)}\
            .h2{background-image:url(icons.svg#home)}\
            .g1{background-image:url(icons.svg#gear)}\
            .g2{background-image:url(icons.svg#gear)}\
            </style></head><body></body></html>";

        let output = run_html(html, &[("icons.svg", "image/svg+xml", svg)]);

        assert!(output.contains("--monolith-0:url("), "{output}");
        assert!(output.contains("#home\");"), "{output}");
        assert!(output.contains("--monolith-1:url("), "{output}");
        assert!(output.contains("#gear\");"), "{output}");
        let expected_home =
            ".h1{background-image:var(--monolith-0)}.h2{background-image:var(--monolith-0)}";
        let expected_gear =
            ".g1{background-image:var(--monolith-1)}.g2{background-image:var(--monolith-1)}";
        assert!(output.contains(expected_home), "{output}");
        assert!(output.contains(expected_gear), "{output}");
    }

    #[test]
    fn skips_at_rule_descriptors_and_uncollapsed_image_set() {
        let url = sample_data_url("SKIP");
        let html = format!(
            "<html><head><style>\
            @font-face {{ src: url(\"{url}\"); }}\
            @counter-style thumbs {{ symbols: url(\"{url}\"); }}\
            @property --x {{ syntax: \"*\"; inherits: false; initial-value: url(\"{url}\"); }}\
            .grad {{ background-image: image-set(\
                linear-gradient(red, blue) 1x, url(\"{url}\") 2x\
            ); }}\
            </style></head><body></body></html>"
        );
        let dom = html_to_dom(html.as_bytes(), "utf-8".to_string());
        let mut session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();

        deduplicate_css_images(&mut session, &dom);
        let output = String::from_utf8(serialize_document(
            dom,
            "utf-8".to_string(),
            &MonolithOptions::default(),
        ))
        .unwrap();

        assert!(!output.contains("--monolith-"), "{output}");
        assert!(!output.contains("var("), "{output}");
        assert_eq!(output.matches(&url).count(), 4, "{output}");
    }

    #[test]
    fn hoists_repeated_images_of_image_sets() {
        let sprite = vec![b'S'; 80];
        let html = "<style>\
            .a{background:image-set(\"sprite.png\" 1x, \"sprite-2x.png\" 2x) no-repeat}\
            .b{background-image:image-set(url(sprite-2x.png) 2x)}\
            .c{background-image:url(sprite-2x.png)}\
            </style>";
        let output = run_html(html, &[("sprite-2x.png", "image/png", &sprite)]);

        assert_eq!(output.matches("data:image/png").count(), 1, "{output}");
        assert!(
            output.contains(
                ".a{background:image-set(var(--monolith-0) 2x) no-repeat}\
                .b{background-image:image-set(var(--monolith-0) 2x)}\
                .c{background-image:var(--monolith-0)}"
            ),
            "{output}"
        );
    }

    #[test]
    fn avoids_colliding_with_existing_monolith_variables_on_resave() {
        let existing = sample_data_url("OLD");
        let fresh = sample_data_url("NEW");
        let html = format!(
            "<html><head>\
            <style>:root{{--monolith-0:url(\"{existing}\");}}</style>\
            <style>.a{{background-image:var(--monolith-0)}}\
            .b{{background-image:url(\"{fresh}\")}}\
            .c{{background-image:url(\"{fresh}\")}}</style>\
            </head><body></body></html>"
        );
        let dom = html_to_dom(html.as_bytes(), "utf-8".to_string());
        let mut session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();

        deduplicate_css_images(&mut session, &dom);
        let output = String::from_utf8(serialize_document(
            dom,
            "utf-8".to_string(),
            &MonolithOptions::default(),
        ))
        .unwrap();

        let expected_root_0 = format!(":root{{--monolith-0:url(\"{}\");}}", existing);
        let expected_root_1 = format!(":root{{--monolith-1:url(\"{}\");}}", fresh);
        let expected_fresh =
            ".b{background-image:var(--monolith-1)}.c{background-image:var(--monolith-1)}";
        assert!(output.contains(&expected_root_0), "{output}");
        assert!(output.contains(&expected_root_1), "{output}");
        assert!(output.contains(expected_fresh), "{output}");
    }

    #[test]
    fn leaves_documents_without_duplicates_or_only_short_urls_unchanged() {
        let short = "data:image/png,SHORT";
        let long_once = sample_data_url("ONCE");
        let html = format!(
            "<html><head><style>\
            .a{{background-image:url(\"{short}\")}}\
            .b{{background-image:url(\"{short}\")}}\
            .c{{background-image:url(\"{long_once}\")}}\
            </style></head><body></body></html>"
        );
        let dom = html_to_dom(html.as_bytes(), "utf-8".to_string());
        let mut session = Session::new(
            None,
            None,
            MonolithOptions {
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();

        deduplicate_css_images(&mut session, &dom);
        let output = String::from_utf8(serialize_document(
            dom,
            "utf-8".to_string(),
            &MonolithOptions::default(),
        ))
        .unwrap();

        assert_eq!(output, html);
    }

    #[test]
    fn registers_injected_style_with_csp_nonce() {
        let sprite = vec![b'C'; 80];
        let stylesheet = b".a{background-image:url(s.png)}.b{background-image:url(s.png)}";
        let html = "<html><head>\
            <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'self'\">\
            <link rel=\"stylesheet\" href=\"app.css\">\
            </head><body></body></html>";

        let output = run_html(
            html,
            &[
                ("app.css", "text/css", stylesheet),
                ("s.png", "image/png", &sprite),
            ],
        );

        let nonce_marker = "<style nonce=\"";
        let style_pos = output
            .find(":root{--monolith-0:")
            .expect("missing :root style");
        let before = &output[..style_pos];
        let has_nonce = before.ends_with('>') && before.rfind(nonce_marker).is_some();
        assert!(has_nonce, "{output}");
        assert!(output.contains("'nonce-"), "{output}");
    }

    #[test]
    fn skips_css_variable_deduplication_in_mhtml() {
        let base = Url::parse("https://example.com/page.html").unwrap();
        let sprite = vec![b'M'; 80];
        let inline_url = sample_data_url("MHTML");
        let html = format!(
            "<html><head><style>\
            .a{{background-image:url(sprite.png)}}\
            .b{{background-image:url(\"{inline_url}\")}}\
            .c{{background-image:url(\"{inline_url}\")}}\
            </style></head><body></body></html>"
        );
        let mut session = Session::new(
            None,
            None,
            MonolithOptions {
                output_format: MonolithOutputFormat::MHTML,
                silent: true,
                ..Default::default()
            },
        )
        .unwrap();
        session.add_asset(
            &base.join("sprite.png").unwrap(),
            &sprite,
            "image/png".to_string(),
            String::new(),
        );
        session.go_offline();

        let doc = create_monolithic_document_from_data(
            session,
            html.as_bytes().to_vec(),
            Some("utf-8".to_string()),
            Some(base.to_string()),
        )
        .unwrap();
        let archive = parse_mhtml(&doc.data, None).unwrap();
        let root_html = String::from_utf8_lossy(&archive.root().data);
        let sprite_url = base.join("sprite.png").unwrap();

        assert!(!root_html.contains("--monolith-"), "{root_html}");
        assert!(!root_html.contains("var("), "{root_html}");
        assert_eq!(root_html.matches(&inline_url).count(), 2, "{root_html}");
        assert!(archive.contains(&sprite_url), "{root_html}");
    }
}
