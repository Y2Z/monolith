//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use monolith::browser::{
        browser_cookies, custom_headers_for_url, merge_browser_headers, render_page,
    };
    use monolith::cookies::Cookie;
    use monolith::core::MonolithOptions;
    use monolith::cors::PageOrigin;
    use monolith::session::Session;
    use monolith::url::Url;

    #[test]
    fn browser_cookies_merges_header_cookies_onto_target_host() {
        let target = Url::parse("https://example.com/app").unwrap();
        let file_cookies = vec![
            Cookie {
                domain: "example.com".to_string(),
                include_subdomains: false,
                path: "/".to_string(),
                https_only: true,
                expires: 0,
                name: "shared".to_string(),
                value: "from-file".to_string(),
            },
            Cookie {
                domain: "example.com".to_string(),
                include_subdomains: false,
                path: "/".to_string(),
                https_only: true,
                expires: 0,
                name: "kept".to_string(),
                value: "yes".to_string(),
            },
            Cookie {
                domain: "cdn.other.com".to_string(),
                include_subdomains: false,
                path: "/".to_string(),
                https_only: true,
                expires: 0,
                name: "shared".to_string(),
                value: "other-host".to_string(),
            },
        ];
        let headers = vec![
            ("Cookie".to_string(), "shared=from-cli; extra=1".to_string()),
            ("Authorization".to_string(), "Bearer tok".to_string()),
        ];

        let merged = browser_cookies(Some(&file_cookies), &headers, Some(&target));

        assert_eq!(merged.len(), 4);
        assert!(merged.iter().any(|c| {
            c.domain == "example.com"
                && !c.include_subdomains
                && c.https_only
                && c.name == "shared"
                && c.value == "from-cli"
        }));
        assert!(
            merged
                .iter()
                .any(|c| { c.domain == "example.com" && c.name == "kept" && c.value == "yes" })
        );
        assert!(
            merged
                .iter()
                .any(|c| { c.domain == "example.com" && c.name == "extra" && c.value == "1" })
        );
        assert!(merged.iter().any(|c| {
            c.domain == "cdn.other.com" && c.name == "shared" && c.value == "other-host"
        }));
    }

    #[test]
    fn custom_headers_for_url_scopes_authorization_and_skips_cookie_and_host() {
        let target = Url::parse("https://example.com/page").unwrap();
        let origin = PageOrigin::of(&target);
        let headers = vec![
            ("Accept-Language".to_string(), "de-DE".to_string()),
            ("Authorization".to_string(), "Bearer secret".to_string()),
            ("Cookie".to_string(), "sid=1".to_string()),
            ("Host".to_string(), "internal.example".to_string()),
        ];

        assert_eq!(
            custom_headers_for_url(&headers, origin.as_ref(), "https://example.com/api"),
            vec![
                ("Accept-Language".to_string(), "de-DE".to_string()),
                ("Authorization".to_string(), "Bearer secret".to_string()),
            ]
        );
        assert_eq!(
            custom_headers_for_url(&headers, origin.as_ref(), "https://cdn.other.com/app.js"),
            vec![("Accept-Language".to_string(), "de-DE".to_string())]
        );
    }

    #[test]
    fn merge_browser_headers_replaces_case_insensitively_and_appends() {
        let existing = vec![
            ("Accept".to_string(), "*/*".to_string()),
            ("accept-language".to_string(), "en-US".to_string()),
        ];
        let overrides = vec![
            ("Accept-Language".to_string(), "de-DE".to_string()),
            ("X-Custom".to_string(), "yes".to_string()),
        ];

        assert_eq!(
            merge_browser_headers(existing, &overrides),
            vec![
                ("Accept".to_string(), "*/*".to_string()),
                ("accept-language".to_string(), "de-DE".to_string()),
                ("X-Custom".to_string(), "yes".to_string()),
            ]
        );
    }

    #[test]
    fn render_page_rejects_custom_host_header() {
        let options = MonolithOptions {
            headers: vec![("Host".to_string(), "internal.example".to_string())],
            silent: true,
            ..Default::default()
        };
        let session = Session::new(None, None, options).unwrap();

        let err = render_page("https://example.com/", &session).unwrap_err();
        assert!(err.contains("Host"), "{}", err);
    }
}
