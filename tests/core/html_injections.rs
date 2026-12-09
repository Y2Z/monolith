//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use base64::{Engine, prelude::BASE64_STANDARD};
    use sha2::{Digest, Sha256};

    use monolith::core::{
        HtmlInjection, HtmlInsertPosition, MonolithOptions, MonolithOutputFormat,
        create_monolithic_document_from_data,
    };
    use monolith::session::Session;

    fn sha256_source(content: &str) -> String {
        format!(
            "'sha256-{}'",
            BASE64_STANDARD.encode(Sha256::digest(content.as_bytes()))
        )
    }

    fn save(html: &str, options: MonolithOptions) -> Vec<u8> {
        let session = Session::new(None, None, options).unwrap();
        create_monolithic_document_from_data(session, html.as_bytes().to_vec(), None, None)
            .unwrap()
            .data
    }

    #[test]
    fn head_end_body_start_and_body_end() {
        let options = MonolithOptions {
            html_injections: vec![
                HtmlInjection::new(
                    HtmlInsertPosition::HeadEnd,
                    "<style>.banner{color:red}</style>",
                ),
                HtmlInjection::new(HtmlInsertPosition::BodyStart, "<p>first</p>"),
                HtmlInjection::new(HtmlInsertPosition::BodyStart, "<p>second</p>"),
                HtmlInjection::new(HtmlInsertPosition::BodyEnd, "<footer>end</footer>"),
            ],
            silent: true,
            ..Default::default()
        };

        let result = String::from_utf8(save(
            "<html><head><title>Page</title></head><body><main>content</main></body></html>",
            options,
        ))
        .unwrap();

        assert!(result.contains("<style>.banner{color:red}</style></head>"));
        assert!(result.contains(
            "<body><p>first</p><p>second</p><main>content</main><footer>end</footer></body>"
        ));
    }

    #[test]
    fn declarative_shadow_dom_banner_preserves_template_contents() {
        let banner = "<monolith-banner>\
            <template shadowrootmode=\"closed\">\
            <style>:host{all:initial;display:block}</style>\
            <div class=\"bar\">Saved with Monolith</div>\
            </template>\
            </monolith-banner>";
        let options = MonolithOptions {
            html_injections: vec![HtmlInjection::new(HtmlInsertPosition::BodyStart, banner)],
            silent: true,
            ..Default::default()
        };

        let result = String::from_utf8(save(
            "<html><head></head><body><p>Hello</p></body></html>",
            options,
        ))
        .unwrap();

        assert!(result.contains(banner));
        assert!(result.contains("</monolith-banner><p>Hello</p>"));
    }

    #[test]
    fn non_utf8_document_encodes_injected_unicode() {
        let options = MonolithOptions {
            html_injections: vec![HtmlInjection::new(
                HtmlInsertPosition::BodyStart,
                "<div class=\"banner\">保存済み — ©</div>",
            )],
            silent: true,
            ..Default::default()
        };

        let result = save(
            "<html><head><meta charset=\"Shift_JIS\"></head><body><p>本文</p></body></html>",
            options,
        );
        let (decoded, _, _) = encoding_rs::SHIFT_JIS.decode(&result);

        assert!(decoded.contains("保存済み"));
        assert!(decoded.contains("&#169;"));
    }

    #[test]
    fn strict_csp_and_isolate_allow_injected_styles_and_data_images() {
        let head_css = ".banner{padding:8px}";
        let shadow_css = ":host{all:initial}";
        let inline_style = "display:block";
        let banner = format!(
            "<monolith-banner style=\"{inline_style}\">\
             <template shadowrootmode=\"closed\">\
             <style>{shadow_css}</style>\
             <img src=\"data:image/svg+xml,<svg/>\"/>\
             </template>\
             </monolith-banner>"
        );
        let options = MonolithOptions {
            html_injections: vec![
                HtmlInjection::new(
                    HtmlInsertPosition::HeadEnd,
                    format!("<style>{head_css}</style>"),
                ),
                HtmlInjection::new(HtmlInsertPosition::BodyStart, banner),
            ],
            isolate: true,
            silent: true,
            ..Default::default()
        };

        let result = String::from_utf8(save(
            "<html><head>\
             <meta http-equiv=\"Content-Security-Policy\" \
                   content=\"style-src 'nonce-abc'; img-src 'self'\">\
             </head><body><p>Hi</p></body></html>",
            options,
        ))
        .unwrap();

        assert!(result.contains(&sha256_source(head_css)));
        assert!(result.contains(&sha256_source(shadow_css)));
        assert!(result.contains("'unsafe-hashes'"));
        assert!(result.contains(&sha256_source(inline_style)));
        assert!(result.contains("img-src data:;"));
    }

    #[test]
    fn remove_styles_and_filters_preserve_injected_banner_and_hash() {
        let head_css = ".banner{background:#111;color:#fff}";
        let options = MonolithOptions {
            html_injections: vec![
                HtmlInjection::new(
                    HtmlInsertPosition::HeadEnd,
                    format!("<style>{head_css}</style>"),
                ),
                HtmlInjection::new(
                    HtmlInsertPosition::BodyStart,
                    "<div class=\"banner\">Saved</div>",
                ),
            ],
            remove_elements: vec!["div".to_string()],
            remove_js: true,
            remove_styles: true,
            silent: true,
            ..Default::default()
        };

        let result = String::from_utf8(save(
            "<html><head><style>body{color:pink}</style></head>\
             <body><div>page div</div><p>kept</p></body></html>",
            options,
        ))
        .unwrap();

        assert!(!result.contains("page div"));
        assert!(!result.contains("body{color:pink}"));
        assert!(result.contains("<style>.banner{background:#111;color:#fff}</style></head>"));
        assert!(result.contains("<body><div class=\"banner\">Saved</div><p>kept</p></body>"));
        assert!(result.contains(&format!("style-src {};", sha256_source(head_css))));
    }

    #[test]
    fn mhtml_includes_injected_html() {
        let options = MonolithOptions {
            html_injections: vec![
                HtmlInjection::new(HtmlInsertPosition::HeadEnd, "<style>.m{color:blue}</style>"),
                HtmlInjection::new(HtmlInsertPosition::BodyStart, "<p>MHTML banner</p>"),
            ],
            output_format: MonolithOutputFormat::MHTML,
            silent: true,
            ..Default::default()
        };

        let result = String::from_utf8(save(
            "<html><head><title>Doc</title></head><body><p>Body</p></body></html>",
            options,
        ))
        .unwrap();

        assert!(result.contains("From: <Saved by Monolith>\r\n"));
        assert!(result.contains("MHTML banner"));
        assert!(result.contains(".m{color:blue}"));
    }

    #[test]
    fn frameset_without_body_skips_body_injections_gracefully() {
        let options = MonolithOptions {
            html_injections: vec![
                HtmlInjection::new(
                    HtmlInsertPosition::HeadEnd,
                    "<meta name=\"injected\" content=\"1\">",
                ),
                HtmlInjection::new(HtmlInsertPosition::BodyStart, "<p>skip</p>"),
                HtmlInjection::new(HtmlInsertPosition::BodyEnd, "<p>skip-end</p>"),
            ],
            silent: true,
            ..Default::default()
        };

        let result = String::from_utf8(save(
            "<html><head></head><frameset><frame src=\"data:text/html,hi\"></frameset></html>",
            options,
        ))
        .unwrap();

        assert!(result.contains("<meta name=\"injected\" content=\"1\"></head>"));
        assert!(!result.contains("skip"));
    }
}
