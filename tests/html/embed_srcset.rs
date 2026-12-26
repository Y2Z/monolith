//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::core::MonolithOptions;
    use monolith::html;
    use monolith::session::Session;
    use monolith::url::{EMPTY_IMAGE_DATA_URL, Url};

    #[test]
    fn small_medium_large() {
        let srcset_value = "small.png 1x, medium.png 1.5x, large.png 2x";
        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };
        let mut session: Session = Session::new(None, None, options).unwrap();
        let embedded_css =
            html::embed_srcset(&mut session, &Url::parse("data:,").unwrap(), srcset_value);

        assert_eq!(
            embedded_css,
            format!("{dataurl} 2x", dataurl = EMPTY_IMAGE_DATA_URL),
        );
    }

    #[test]
    fn small_medium_only_medium_has_scale() {
        let srcset_value = "small.png, medium.png 1.5x";
        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };
        let mut session: Session = Session::new(None, None, options).unwrap();
        let embedded_css =
            html::embed_srcset(&mut session, &Url::parse("data:,").unwrap(), srcset_value);

        assert_eq!(
            embedded_css,
            format!("{dataurl} 1.5x", dataurl = EMPTY_IMAGE_DATA_URL),
        );
    }

    #[test]
    fn commas_within_file_names() {
        let srcset_value = "small,s.png 1x, large,l.png 2x";
        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };
        let mut session: Session = Session::new(None, None, options).unwrap();
        let embedded_css =
            html::embed_srcset(&mut session, &Url::parse("data:,").unwrap(), srcset_value);

        assert_eq!(
            embedded_css,
            format!("{dataurl} 2x", dataurl = EMPTY_IMAGE_DATA_URL),
        );
    }

    #[test]
    fn narrow_whitespaces_within_file_names() {
        let srcset_value = "small\u{202f}s.png 1x, large\u{202f}l.png 2x";
        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };
        let mut session: Session = Session::new(None, None, options).unwrap();
        let embedded_css =
            html::embed_srcset(&mut session, &Url::parse("data:,").unwrap(), srcset_value);

        assert_eq!(
            embedded_css,
            format!("{dataurl} 2x", dataurl = EMPTY_IMAGE_DATA_URL),
        );
    }

    #[test]
    fn tabs_and_newlines_after_commas() {
        let srcset_value = "small-s.png 1x,\tmedium,m.png 2x,\nlarge-l.png 3x";
        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };
        let mut session: Session = Session::new(None, None, options).unwrap();
        let embedded_css =
            html::embed_srcset(&mut session, &Url::parse("data:,").unwrap(), srcset_value);

        assert_eq!(
            embedded_css,
            format!("{dataurl} 3x", dataurl = EMPTY_IMAGE_DATA_URL),
        );
    }

    #[test]
    fn no_whitespace_after_commas() {
        let srcset_value = "small-s.png 1x,medium-m.png 2x,large-l.png 3x";
        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };
        let mut session: Session = Session::new(None, None, options).unwrap();
        let embedded_css =
            html::embed_srcset(&mut session, &Url::parse("data:,").unwrap(), srcset_value);

        assert_eq!(
            embedded_css,
            format!("{dataurl} 3x", dataurl = EMPTY_IMAGE_DATA_URL),
        );
    }

    #[test]
    fn last_without_descriptor() {
        let srcset_value = "small-s.png 400w, medium-m.png 800w, large-l.png";
        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };
        let mut session: Session = Session::new(None, None, options).unwrap();
        let embedded_css =
            html::embed_srcset(&mut session, &Url::parse("data:,").unwrap(), srcset_value);

        assert_eq!(
            embedded_css,
            format!("{dataurl} 800w", dataurl = EMPTY_IMAGE_DATA_URL),
        );
    }

    #[test]
    fn img_srcset_collapses_to_highest_resolution_src() {
        let base = Url::parse("https://example.com/").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.add_asset(
            &Url::parse("https://example.com/small.jpg").unwrap(),
            b"SMALL",
            "image/jpeg".to_string(),
            String::new(),
        );
        session.add_asset(
            &Url::parse("https://example.com/large.jpg").unwrap(),
            b"LARGE",
            "image/jpeg".to_string(),
            String::new(),
        );

        let dom = html::html_to_dom(
            b"<img src=\"small.jpg\" srcset=\"small.jpg 400w, large.jpg 1600w\" sizes=\"100vw\">",
            "utf-8".to_string(),
        );
        html::walk(&mut session, &base, &dom.document);
        let result = String::from_utf8(html::serialize_document(
            dom,
            "utf-8".to_string(),
            &MonolithOptions::default(),
        ))
        .unwrap();

        assert!(result.contains("LARGE"), "{result}");
        assert!(!result.contains("SMALL"), "{result}");
        assert!(!result.contains("srcset="), "{result}");
        assert!(!result.contains("sizes="), "{result}");
    }

    #[test]
    fn picture_picks_highest_resolution_and_prefers_avif_then_webp() {
        let base = Url::parse("https://example.com/").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        for (path, media_type, body) in [
            ("hero-400.avif", "image/avif", b"AVIF400".as_slice()),
            ("hero-1600.avif", "image/avif", b"AVIF1600".as_slice()),
            ("hero-1600.webp", "image/webp", b"WEBP1600".as_slice()),
            ("hero-1600.jpg", "image/jpeg", b"JPEG1600".as_slice()),
            ("dark-1x.webp", "image/webp", b"DARK1X".as_slice()),
            ("dark-2x.avif", "image/avif", b"DARK2X".as_slice()),
            ("dark-2x.webp", "image/webp", b"DARK2XWEBP".as_slice()),
        ] {
            session.add_asset(
                &base.join(path).unwrap(),
                body,
                media_type.to_string(),
                String::new(),
            );
        }

        let input = b"<picture>\
            <source media=\"(prefers-color-scheme: dark)\" type=\"image/avif\" srcset=\"dark-2x.avif 2x\">\
            <source media=\"(prefers-color-scheme: dark)\" type=\"image/webp\" srcset=\"dark-1x.webp 1x, dark-2x.webp 2x\">\
            <source type=\"image/avif\" srcset=\"hero-400.avif 400w, hero-1600.avif 1600w\">\
            <source type=\"image/webp\" srcset=\"hero-1600.webp 1600w\">\
            <img src=\"hero-1600.jpg\" srcset=\"hero-1600.jpg 1600w\">\
        </picture>";
        let dom = html::html_to_dom(input, "utf-8".to_string());
        html::walk(&mut session, &base, &dom.document);
        let result = String::from_utf8(html::serialize_document(
            dom,
            "utf-8".to_string(),
            &MonolithOptions::default(),
        ))
        .unwrap();

        assert!(result.contains("AVIF1600"), "{result}");
        assert!(!result.contains("AVIF400"), "{result}");
        assert!(!result.contains("WEBP1600"), "{result}");
        assert!(!result.contains("JPEG1600"), "{result}");
        // Media-conditional art direction is preserved, deduplicated to one best source
        assert_eq!(result.matches("<source").count(), 1, "{result}");
        assert!(
            result.contains(&dataurl::base64::encode(b"DARK2X")),
            "{result}"
        );
        assert!(
            !result.contains(&dataurl::base64::encode(b"DARK1X")),
            "{result}"
        );
        assert!(
            !result.contains(&dataurl::base64::encode(b"DARK2XWEBP")),
            "{result}"
        );
    }

    #[test]
    fn picture_prefers_higher_resolution_over_format() {
        let base = Url::parse("https://example.com/").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.add_asset(
            &base.join("small.avif").unwrap(),
            b"SMALLAVIF",
            "image/avif".to_string(),
            String::new(),
        );
        session.add_asset(
            &base.join("large.jpg").unwrap(),
            b"LARGEJPG",
            "image/jpeg".to_string(),
            String::new(),
        );

        let input = b"<picture>\
            <source type=\"image/avif\" srcset=\"small.avif 400w\">\
            <img src=\"large.jpg\" srcset=\"large.jpg 1600w\">\
        </picture>";
        let dom = html::html_to_dom(input, "utf-8".to_string());
        html::walk(&mut session, &base, &dom.document);
        let result = String::from_utf8(html::serialize_document(
            dom,
            "utf-8".to_string(),
            &MonolithOptions::default(),
        ))
        .unwrap();

        assert!(result.contains("LARGEJPG"), "{result}");
        assert!(!result.contains("SMALLAVIF"), "{result}");
        assert!(!result.contains("<source"), "{result}");
    }

    #[test]
    fn picture_falls_back_when_best_candidate_is_unavailable() {
        let base = Url::parse("file:///monolith-no-such-dir/page.html").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.add_asset(
            &base.join("fallback.webp").unwrap(),
            b"FALLBACKWEBP",
            "image/webp".to_string(),
            String::new(),
        );

        let input = b"<picture>\
            <source type=\"image/avif\" srcset=\"missing.avif 1600w\">\
            <source type=\"image/webp\" srcset=\"fallback.webp 1600w\">\
            <img src=\"missing.jpg\">\
        </picture>";
        let dom = html::html_to_dom(input, "utf-8".to_string());
        html::walk(&mut session, &base, &dom.document);
        let result = String::from_utf8(html::serialize_document(
            dom,
            "utf-8".to_string(),
            &MonolithOptions::default(),
        ))
        .unwrap();

        assert!(result.contains("FALLBACKWEBP"), "{result}");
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
    use monolith::core::MonolithOptions;
    use monolith::html;
    use monolith::session::Session;
    use monolith::url::{EMPTY_IMAGE_DATA_URL, Url};

    #[test]
    fn trailing_comma() {
        let srcset_value = "small.png 1x, large.png 2x,";
        let options = MonolithOptions {
            remove_images: true,
            silent: true,
            ..Default::default()
        };
        let mut session: Session = Session::new(None, None, options).unwrap();
        let embedded_css =
            html::embed_srcset(&mut session, &Url::parse("data:,").unwrap(), srcset_value);

        assert_eq!(
            embedded_css,
            format!("{dataurl} 2x", dataurl = EMPTY_IMAGE_DATA_URL),
        );
    }
}
