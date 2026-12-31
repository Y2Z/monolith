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
    fn img_srcset_collapses_to_highest_resolution() {
        let base = Url::parse("https://example.com/").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.add_asset(
            &Url::parse("https://example.com/small.jpg").unwrap(),
            &b"SMALL".to_vec(),
            "image/jpeg".to_string(),
            String::new(),
        );
        session.add_asset(
            &Url::parse("https://example.com/large.jpg").unwrap(),
            &b"LARGE".to_vec(),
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

        // Without the width and sizes the image would be as wide as its file is
        let large = dataurl::base64::encode(b"LARGE");
        assert!(
            result.contains(&format!(
                "<img src=\"\" srcset=\"data:image/jpeg;base64,{large} 1600w\" sizes=\"100vw\">"
            )),
            "{result}"
        );
    }

    #[test]
    fn images_keep_the_size_they_are_shown_in() {
        let base = Url::parse("https://example.com/").unwrap();
        let large = format!(
            "data:image/png;base64,{}",
            dataurl::base64::encode(b"LARGE")
        );

        for (input, expected) in [
            (
                "<img src=\"small.png\" srcset=\"large.png 2x\">",
                format!("<img src=\"\" srcset=\"{large} 2x\">"),
            ),
            (
                "<img srcset=\"small.png, large.png 1.5x\">",
                format!("<img srcset=\"{large} 1.5x\">"),
            ),
            // Browsers take sizes from the first element that fits
            (
                "<picture><source srcset=\"small.png 400w\" sizes=\"300px\">\
                    <img src=\"small.png\" srcset=\"large.png 800w\"></picture>",
                format!(
                    "<picture><img src=\"\" srcset=\"{large} 800w\" sizes=\"300px\"></picture>"
                ),
            ),
        ] {
            let options = MonolithOptions {
                silent: true,
                ..Default::default()
            };
            let mut session = Session::new(None, None, options).unwrap();
            for (path, body) in [("small.png", b"SMALL"), ("large.png", b"LARGE")] {
                session.add_asset(
                    &base.join(path).unwrap(),
                    &body.to_vec(),
                    "image/png".to_string(),
                    String::new(),
                );
            }

            let dom = html::html_to_dom(input.as_bytes(), "utf-8".to_string());
            html::walk(&mut session, &base, &dom.document);
            let result = String::from_utf8(html::serialize_document(
                dom,
                "utf-8".to_string(),
                &MonolithOptions::default(),
            ))
            .unwrap();

            assert!(result.contains(&expected), "{input}\n{result}");
        }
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
                &body.to_vec(),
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

        assert!(
            result.contains(&dataurl::base64::encode(b"AVIF1600")),
            "{result}"
        );
        assert!(
            !result.contains(&dataurl::base64::encode(b"AVIF400")),
            "{result}"
        );
        assert!(
            !result.contains(&dataurl::base64::encode(b"WEBP1600")),
            "{result}"
        );
        assert!(
            !result.contains(&dataurl::base64::encode(b"JPEG1600")),
            "{result}"
        );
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
            &b"SMALLAVIF".to_vec(),
            "image/avif".to_string(),
            String::new(),
        );
        session.add_asset(
            &base.join("large.jpg").unwrap(),
            &b"LARGEJPG".to_vec(),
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

        assert!(
            result.contains(&dataurl::base64::encode(b"LARGEJPG")),
            "{result}"
        );
        assert!(
            !result.contains(&dataurl::base64::encode(b"SMALLAVIF")),
            "{result}"
        );
        assert!(!result.contains("<source"), "{result}");
    }

    #[test]
    fn picture_falls_back_when_best_candidate_is_unavailable() {
        let base = Url::parse("https://example.com/page.html").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.add_asset(
            &base.join("fallback.webp").unwrap(),
            &b"FALLBACKWEBP".to_vec(),
            "image/webp".to_string(),
            String::new(),
        );
        session.go_offline();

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

        assert!(
            result.contains(&dataurl::base64::encode(b"FALLBACKWEBP")),
            "{result}"
        );
        assert!(!result.contains("missing.avif"), "{result}");
    }

    #[test]
    fn video_and_audio_deduplicate_sources_preserving_tracks_and_fallback() {
        let base = Url::parse("https://example.com/").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        for (path, media_type, body) in [
            ("clip.webm", "video/webm", b"WEBMVID".as_slice()),
            ("clip.mp4", "video/mp4", b"MP4VID".as_slice()),
            ("clip.ogv", "video/ogg", b"OGGVID".as_slice()),
            ("song.wav", "audio/wav", b"WAVAUD".as_slice()),
            ("song.ogg", "audio/ogg", b"OGGAUD".as_slice()),
            ("song.mp3", "audio/mpeg", b"MP3AUD".as_slice()),
            ("song.m4a", "audio/mp4", b"M4AAUD".as_slice()),
        ] {
            session.add_asset(
                &base.join(path).unwrap(),
                &body.to_vec(),
                media_type.to_string(),
                String::new(),
            );
        }

        let input = b"<video>\
            <source src=\"clip.webm\" type=\"video/webm\">\
            <source src=\"clip.mp4\" type='video/mp4; codecs=\"avc1\"'>\
            <source src=\"clip.ogv\" type=\"video/ogg\">\
            <track src=\"data:text/vtt,WEBVTT\">\
            Fallback text\
        </video>\
        <audio>\
            <source src=\"song.wav\" type=\"audio/wav\">\
            <source src=\"song.ogg\" type=\"audio/ogg\">\
            <source src=\"song.mp3\" type=\"audio/mpeg\">\
            <source src=\"song.m4a\" type=\"audio/mp4\">\
        </audio>";
        let dom = html::html_to_dom(input, "utf-8".to_string());
        html::walk(&mut session, &base, &dom.document);
        let result = String::from_utf8(html::serialize_document(
            dom,
            "utf-8".to_string(),
            &MonolithOptions::default(),
        ))
        .unwrap();

        assert!(result.contains("MP4VID"), "{result}");
        assert!(!result.contains("WEBMVID"), "{result}");
        assert!(!result.contains("OGGVID"), "{result}");
        assert!(result.contains("<track"), "{result}");
        assert!(result.contains("Fallback text"), "{result}");
        assert!(result.contains("M4AAUD"), "{result}");
        assert!(!result.contains("MP3AUD"), "{result}");
        assert!(!result.contains("OGGAUD"), "{result}");
        assert!(!result.contains("WAVAUD"), "{result}");
        assert_eq!(result.matches("<source").count(), 2, "{result}");
    }

    #[test]
    fn video_falls_back_to_next_source_when_preferred_is_unavailable() {
        let base = Url::parse("https://example.com/page.html").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.add_asset(
            &base.join("clip.webm").unwrap(),
            &b"WEBMFALLBACK".to_vec(),
            "video/webm".to_string(),
            String::new(),
        );
        session.go_offline();

        let input = b"<video>\
            <source src=\"missing.mp4\" type=\"video/mp4\">\
            <source src=\"clip.webm\" type=\"video/webm\">\
        </video>";
        let dom = html::html_to_dom(input, "utf-8".to_string());
        html::walk(&mut session, &base, &dom.document);
        let result = String::from_utf8(html::serialize_document(
            dom,
            "utf-8".to_string(),
            &MonolithOptions::default(),
        ))
        .unwrap();

        assert!(result.contains("WEBMFALLBACK"), "{result}");
        assert!(!result.contains("missing.mp4"), "{result}");
        assert_eq!(result.matches("<source").count(), 1, "{result}");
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
