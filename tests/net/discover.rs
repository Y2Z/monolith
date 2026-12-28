//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::url::Url;
    use monolith::{
        AssetKind, DiscoveredAsset, MonolithOptions, Session, create_monolithic_document_from_data,
        discover_css_assets, discover_html_assets,
    };

    #[test]
    fn discovers_image_set_strings_but_not_their_types() {
        let css = r#"a { background-image: image-set("a.avif" type("image/avif"), "a.png" 2x) }
        b { background: -webkit-image-set("b.png" 1x, "" 2x) }
        c { background-image: image-set("c.png" 2x, "c.webp" 2x, "c.avif" type("image/avif") 2x) }"#;
        let base = Url::parse("https://example.com/css/style.css").unwrap();

        let urls: Vec<String> = discover_css_assets(css, &base, &MonolithOptions::default())
            .iter()
            .map(|asset| asset.url.to_string())
            .collect();

        assert_eq!(
            urls,
            vec![
                "https://example.com/css/a.png",
                "https://example.com/css/b.png",
                "https://example.com/css/c.avif",
            ]
        );
    }

    #[test]
    fn discovers_html_subresources_including_cors_and_base() {
        let html = br#"<!doctype html>
        <html>
        <head>
            <base href="https://cdn.example.com/static/">
            <link rel="stylesheet" href="app.css">
            <link rel="stylesheet" href="app.css#dup">
            <script type="module" src="mod.js"></script>
            <style>
                @font-face { src: url("font.woff2"); }
            </style>
        </head>
        <body>
            <img src="hero.png" crossorigin="anonymous" srcset="hero-2x.png 2x">
            <iframe src="https://example.com/frame.html"></iframe>
        </body>
        </html>"#;

        let base = Url::parse("https://example.com/page/").unwrap();
        let assets = discover_html_assets(html, None, &base, &MonolithOptions::default());

        assert_eq!(
            assets,
            vec![
                DiscoveredAsset {
                    url: Url::parse("https://cdn.example.com/static/app.css").unwrap(),
                    kind: AssetKind::Css,
                },
                DiscoveredAsset {
                    url: Url::parse("https://cdn.example.com/static/mod.js").unwrap(),
                    kind: AssetKind::Other,
                },
                DiscoveredAsset {
                    url: Url::parse("https://cdn.example.com/static/font.woff2").unwrap(),
                    kind: AssetKind::Other,
                },
                DiscoveredAsset {
                    url: Url::parse("https://cdn.example.com/static/hero-2x.png").unwrap(),
                    kind: AssetKind::Other,
                },
                DiscoveredAsset {
                    url: Url::parse("https://example.com/frame.html").unwrap(),
                    kind: AssetKind::Html,
                },
            ]
        );
    }

    #[test]
    fn discovers_html_assets_respecting_options_and_domains() {
        let html = br#"<html>
        <head>
            <link rel="stylesheet" href="https://allowed.example/style.css">
            <script src="https://allowed.example/app.js"></script>
        </head>
        <body>
            <img src="https://allowed.example/a.png">
            <img src="https://blocked.example/b.png">
        </body>
        </html>"#;

        let options = MonolithOptions {
            remove_js: true,
            domains: Some(vec!["allowed.example".to_string()]),
            whitelist_domains: true,
            ..Default::default()
        };
        let base = Url::parse("https://allowed.example/").unwrap();
        let assets = discover_html_assets(html, None, &base, &options);

        assert_eq!(
            assets,
            vec![
                DiscoveredAsset {
                    url: Url::parse("https://allowed.example/style.css").unwrap(),
                    kind: AssetKind::Css,
                },
                DiscoveredAsset {
                    url: Url::parse("https://allowed.example/a.png").unwrap(),
                    kind: AssetKind::Other,
                },
            ]
        );
    }

    #[test]
    fn discovers_css_imports_images_and_fonts() {
        let css = r#"
            @import "nested.css";
            @font-face {
                font-family: Demo;
                src: url(demo.woff2);
            }
            body {
                background-image: url("bg.png");
            }
        "#;
        let base = Url::parse("https://example.com/styles/main.css").unwrap();

        let all = discover_css_assets(css, &base, &MonolithOptions::default());
        assert_eq!(
            all,
            vec![
                DiscoveredAsset {
                    url: Url::parse("https://example.com/styles/nested.css").unwrap(),
                    kind: AssetKind::Css,
                },
                DiscoveredAsset {
                    url: Url::parse("https://example.com/styles/demo.woff2").unwrap(),
                    kind: AssetKind::Other,
                },
                DiscoveredAsset {
                    url: Url::parse("https://example.com/styles/bg.png").unwrap(),
                    kind: AssetKind::Other,
                },
            ]
        );

        let no_fonts = MonolithOptions {
            remove_fonts: true,
            remove_images: true,
            ..Default::default()
        };
        let filtered = discover_css_assets(css, &base, &no_fonts);
        assert_eq!(
            filtered,
            vec![DiscoveredAsset {
                url: Url::parse("https://example.com/styles/nested.css").unwrap(),
                kind: AssetKind::Css,
            }]
        );
    }

    #[test]
    fn discovers_css_urls_whatever_their_case() {
        let css = r#"
            @IMPORT "nested.css";
            @Font-Face { src: URL("demo.woff2"); }
            body { background: URL("bg.png"); }
        "#;
        let base = Url::parse("https://example.com/styles/main.css").unwrap();
        let options = MonolithOptions {
            remove_fonts: true,
            ..Default::default()
        };

        let urls: Vec<String> = discover_css_assets(css, &base, &options)
            .iter()
            .map(|asset| asset.url.to_string())
            .collect();
        assert_eq!(
            urls,
            [
                "https://example.com/styles/nested.css",
                "https://example.com/styles/bg.png"
            ]
        );
    }

    #[test]
    fn discovers_no_css_urls_that_are_not_assets() {
        let css = r#"
            @namespace url(http://www.w3.org/1999/xhtml);
            @namespace svg url("http://www.w3.org/2000/svg");
            svg|a { clip-path: url('#clip'); background: url("bg.png"); }
        "#;
        let base = Url::parse("https://example.com/styles/main.css").unwrap();

        let urls: Vec<String> = discover_css_assets(css, &base, &MonolithOptions::default())
            .iter()
            .map(|asset| asset.url.to_string())
            .collect();
        assert_eq!(urls, ["https://example.com/styles/bg.png"]);
    }

    #[test]
    fn discovers_no_css_images_wherever_they_are_in_values() {
        let css = r#"
            a:hover { background: no-repeat url(a.png) }
            p { color: red; background: #fff center url("b.png"); src: url("c.bin") }
        "#;
        let base = Url::parse("https://example.com/styles/main.css").unwrap();
        let options = MonolithOptions {
            remove_images: true,
            ..Default::default()
        };

        let urls: Vec<String> = discover_css_assets(css, &base, &options)
            .iter()
            .map(|asset| asset.url.to_string())
            .collect();
        assert_eq!(urls, ["https://example.com/styles/c.bin"]);
    }

    #[test]
    fn discovers_table_background_attributes() {
        let html = b"<table background=\"table.png\"><thead background=\"thead.png\">\
            <tr background=\"tr.png\"><th background=\"th.png\"></th></tr></thead>\
            <tbody background=\"tbody.png\"><tr><td background=\"td.png\"></td></tr></tbody>\
            <tfoot background=\"tfoot.png\"></tfoot></table>";
        let base = Url::parse("https://example.com/").unwrap();

        let all = discover_html_assets(html, None, &base, &MonolithOptions::default());
        let mut paths: Vec<&str> = all.iter().map(|asset| asset.url.path()).collect();
        paths.sort();
        assert_eq!(
            paths,
            [
                "/table.png",
                "/tbody.png",
                "/td.png",
                "/tfoot.png",
                "/th.png",
                "/thead.png",
                "/tr.png"
            ]
        );

        let no_images = MonolithOptions {
            remove_images: true,
            ..Default::default()
        };
        assert!(discover_html_assets(html, None, &base, &no_images).is_empty());
    }

    #[test]
    fn offline_assembly_from_discovered_assets() {
        let html = b"<!doctype html><html><head>\
            <link rel=\"stylesheet\" href=\"/app.css\"></head>\
            <body><p>Hi</p></body></html>";
        let css = "body{background-image:url('/bg.png')}";
        let base = Url::parse("https://example.com/").unwrap();
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };

        // Step 1: Discover HTML assets
        let html_assets = discover_html_assets(html, None, &base, &options);
        assert_eq!(html_assets.len(), 1);
        assert_eq!(html_assets[0].kind, AssetKind::Css);

        // Step 2: Discover nested CSS assets
        let css_assets = discover_css_assets(css, &html_assets[0].url, &options);
        assert_eq!(css_assets.len(), 1);
        assert_eq!(css_assets[0].url.as_str(), "https://example.com/bg.png");

        // Step 3: Populate assets fetched externally and assemble offline
        let mut session = Session::new(None, None, options).unwrap();
        session.add_asset(
            &html_assets[0].url,
            &css.as_bytes().to_vec(),
            "text/css".to_string(),
            "utf-8".to_string(),
        );
        session.add_asset(
            &css_assets[0].url,
            &b"\x89PNG\r\n\x1a\n".to_vec(),
            "image/png".to_string(),
            "".to_string(),
        );
        session.go_offline();

        let doc = create_monolithic_document_from_data(
            session,
            html.to_vec(),
            Some("utf-8".to_string()),
            Some(base.to_string()),
        )
        .unwrap();
        let output = String::from_utf8(doc.data).unwrap();

        assert!(output.contains("data:image/png"));
        assert!(doc.failed_assets.is_empty());
    }

    #[test]
    fn discovers_html_assets_with_meta_charset_and_base_url_override() {
        let html = b"<meta charset=\"windows-1252\"><img src=\"caf\xe9.png\">";
        let base = Url::parse("https://example.com/page").unwrap();
        let options = MonolithOptions {
            base_url: Some("https://cdn.example.com/assets/".to_string()),
            ..Default::default()
        };

        let assets = discover_html_assets(html, None, &base, &options);
        assert_eq!(
            assets,
            vec![DiscoveredAsset {
                url: Url::parse("https://cdn.example.com/assets/caf%C3%A9.png").unwrap(),
                kind: AssetKind::Other,
            }]
        );
    }

    #[test]
    fn discovers_object_embed_and_srcdoc_assets() {
        let html = br#"<html><body>
            <object data="/movie.swf"></object>
            <embed src="/clip.pdf">
            <iframe srcdoc="<base href='https://sub.example.com/'><img src='pic.png'>"></iframe>
        </body></html>"#;
        let base = Url::parse("https://example.com/").unwrap();
        let assets = discover_html_assets(html, None, &base, &MonolithOptions::default());

        assert_eq!(
            assets,
            vec![
                DiscoveredAsset {
                    url: Url::parse("https://example.com/movie.swf").unwrap(),
                    kind: AssetKind::Other,
                },
                DiscoveredAsset {
                    url: Url::parse("https://example.com/clip.pdf").unwrap(),
                    kind: AssetKind::Other,
                },
                DiscoveredAsset {
                    url: Url::parse("https://sub.example.com/pic.png").unwrap(),
                    kind: AssetKind::Other,
                },
            ]
        );
    }

    #[test]
    fn discovers_only_preferred_font_and_picture_variants() {
        let html = br#"<html>
        <head>
            <style>
                @font-face {
                    font-family: Inter;
                    src: url("inter.eot");
                    src: url("inter.eot?#iefix") format("embedded-opentype"),
                         url("inter.woff2") format("woff2"),
                         url("inter.woff") format("woff"),
                         url("inter.ttf") format("truetype");
                }
            </style>
        </head>
        <body>
            <picture>
                <source media="(prefers-color-scheme: dark)" type="image/avif" srcset="dark-800.avif 800w, dark-1600.avif 1600w">
                <source media="(prefers-color-scheme: dark)" type="image/webp" srcset="dark-1600.webp 1600w">
                <source type="image/avif" srcset="hero-400.avif 400w, hero-1600.avif 1600w">
                <source type="image/webp" srcset="hero-1600.webp 1600w">
                <img src="hero-800.jpg" srcset="hero-400.jpg 400w, hero-1600.jpg 1600w">
            </picture>
            <video>
                <source src="clip.webm" type="video/webm">
                <source src="clip.mp4" type="video/mp4">
                <source src="clip.ogv" type="video/ogg">
            </video>
            <audio>
                <source src="song.wav" type="audio/wav">
                <source src="song.ogg" type="audio/ogg">
                <source src="song.mp3" type="audio/mpeg">
            </audio>
        </body>
        </html>"#;
        let base = Url::parse("https://example.com/").unwrap();
        let urls: Vec<String> =
            discover_html_assets(html, None, &base, &MonolithOptions::default())
                .iter()
                .map(|asset| asset.url.to_string())
                .collect();

        assert_eq!(
            urls,
            vec![
                "https://example.com/inter.woff2",
                "https://example.com/dark-1600.avif",
                "https://example.com/hero-1600.avif",
                "https://example.com/clip.mp4",
                "https://example.com/song.mp3",
            ]
        );
    }
}
