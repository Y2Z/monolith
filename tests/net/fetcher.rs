//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use monolith::cache::Cache;
    use monolith::cookies::Cookie;
    use monolith::core::{MonolithError, MonolithOptions, create_monolithic_document};
    use monolith::net::{FetchRequest, FetchResponse, Fetcher, parse_header};
    use monolith::replay::SNAPSHOT_SCRIPT;
    use monolith::session::{MonolithEvent, Session};
    use monolith::url::Url;
    use monolith::{
        MonolithOutputFormat, create_output_file, format_output_path, output_file_pattern,
        untitled_name,
    };

    struct MockFetcher {
        responses: HashMap<String, FetchResponse>,
        requests: Arc<Mutex<Vec<FetchRequest>>>,
    }

    impl Fetcher for MockFetcher {
        fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse, MonolithError> {
            self.requests.lock().unwrap().push(request.clone());
            self.responses
                .get(request.url.as_str())
                .cloned()
                .ok_or_else(|| MonolithError::HttpStatus {
                    url: request.url.to_string(),
                    status: 404,
                })
        }
    }

    #[test]
    fn snapshot_script_is_exported() {
        assert!(SNAPSHOT_SCRIPT.contains("adoptedStyleMarker"));
        assert!(SNAPSHOT_SCRIPT.contains("shadowrootmode"));
        assert!(SNAPSHOT_SCRIPT.contains("finally"));
    }

    #[test]
    fn crate_root_reexports_output_path_helpers() {
        let url = Url::parse("https://example.com/articles/hello.html").unwrap();
        let name = untitled_name(&url);
        assert_eq!(name, "hello");

        let pattern = output_file_pattern("/tmp/out/", "%title%.%extension%");
        assert_eq!(pattern, "/tmp/out/%title%.%extension%");

        let formatted = format_output_path(&pattern, &name, Some(&url), MonolithOutputFormat::HTML);
        assert_eq!(formatted, "/tmp/out/hello.html");

        let dir = tempfile::TempDir::new().unwrap();
        let target = dir.path().join("saved.html");
        let (_file, actual) = create_output_file(target.to_str().unwrap()).unwrap();
        assert_eq!(actual, target.to_str().unwrap());
    }

    #[test]
    fn custom_fetcher_embeds_subresources_and_forwards_headers() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                body: b"<!doctype html><html><head><title>Mock</title>\
                    <link rel=\"stylesheet\" href=\"/app.css\"></head>\
                    <body><p>Hello</p></body></html>"
                    .to_vec(),
            },
        );
        responses.insert(
            "https://example.com/app.css".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/app.css").unwrap(),
                status: 302,
                headers: vec![("Location".to_string(), "/final.css".to_string())],
                body: vec![],
            },
        );
        responses.insert(
            "https://example.com/final.css".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/final.css").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/css".to_string())],
                body: b"body{color:red}".to_vec(),
            },
        );

        let requests: Arc<Mutex<Vec<FetchRequest>>> = Arc::new(Mutex::new(vec![]));
        let fetcher = Arc::new(MockFetcher {
            responses,
            requests: Arc::clone(&requests),
        });
        let events: Arc<Mutex<Vec<MonolithEvent>>> = Arc::new(Mutex::new(vec![]));
        let log = Arc::clone(&events);

        let options = MonolithOptions {
            headers: vec![("X-App".to_string(), "MonolithMobile".to_string())],
            silent: true,
            threads: 2,
            ..Default::default()
        };
        let mut session = Session::new(Some(Cache::new(0, None)), None, options).unwrap();
        session.set_fetcher(fetcher);
        session.set_observer(Arc::new(move |event| {
            log.lock().unwrap().push(event);
        }));

        let doc = create_monolithic_document(session, "https://example.com/".to_string()).unwrap();
        let html = String::from_utf8(doc.data).unwrap();

        assert_eq!(doc.title.as_deref(), Some("Mock"));
        assert_eq!(doc.final_url.unwrap().as_str(), "https://example.com/");
        assert_eq!(doc.encoding.as_deref(), Some("utf-8"));
        assert!(doc.failed_assets.is_empty());
        assert!(html.contains("body{color:red}"));

        let requests = requests.lock().unwrap();
        let saw_header = requests.iter().any(|req| {
            req.headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("x-app") && value == "MonolithMobile"
            })
        });
        assert!(saw_header);
        assert!(
            requests
                .iter()
                .any(|req| req.url.as_str() == "https://example.com/final.css")
        );

        let events = events.lock().unwrap();
        let saw_fetched = events.iter().any(|event| {
            matches!(
                event,
                MonolithEvent::Fetched { final_url, .. }
                    if final_url == "https://example.com/final.css"
            )
        });
        assert!(saw_fetched);
        #[cfg(feature = "threads")]
        {
            let saw_progress = events
                .iter()
                .any(|event| matches!(event, MonolithEvent::Progress { .. }));
            assert!(saw_progress);
        }
    }

    #[test]
    fn custom_fetcher_respects_max_asset_size() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/big.bin".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/big.bin").unwrap(),
                status: 200,
                headers: vec![(
                    "Content-Type".to_string(),
                    "application/octet-stream".to_string(),
                )],
                body: vec![0u8; 100],
            },
        );
        let fetcher = Arc::new(MockFetcher {
            responses,
            requests: Arc::new(Mutex::new(vec![])),
        });

        let options = MonolithOptions {
            max_asset_size: Some(10),
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.set_fetcher(fetcher);

        let url = Url::parse("https://example.com/big.bin").unwrap();
        let err = session.retrieve_asset(&url, &url).unwrap_err();
        assert!(matches!(
            err,
            MonolithError::SizeLimitExceeded { limit: 10, .. }
        ));
    }

    #[test]
    fn fetch_request_forwards_timeout_insecure_max_bytes_and_cancel() {
        let html = b"<!doctype html><html><head>\
            <link rel=\"stylesheet\" href=\"/style.css\">\
            </head><body>ok</body></html>";
        let css = b"body{color:blue}";
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                body: html.to_vec(),
            },
        );
        responses.insert(
            "https://example.com/style.css".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/style.css").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/css".to_string())],
                body: css.to_vec(),
            },
        );

        let requests: Arc<Mutex<Vec<FetchRequest>>> = Arc::new(Mutex::new(vec![]));
        let fetcher = Arc::new(MockFetcher {
            responses,
            requests: Arc::clone(&requests),
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let options = MonolithOptions {
            timeout: 15,
            insecure: true,
            max_asset_size: Some(200),
            max_total_size: Some(150),
            remove_images: true,
            silent: true,
            threads: 1,
            ..Default::default()
        };
        let mut session = Session::new(Some(Cache::new(0, None)), None, options).unwrap();
        session.set_fetcher(fetcher);
        session.set_cancel(Arc::clone(&cancel));

        let _doc = create_monolithic_document(session, "https://example.com/".to_string()).unwrap();

        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2);

        let doc_req = &requests[0];
        assert_eq!(doc_req.timeout, Some(Duration::from_secs(15)));
        assert!(doc_req.insecure);
        assert_eq!(doc_req.max_bytes, Some(150));
        assert!(!doc_req.is_cancelled());

        let css_req = &requests[1];
        assert_eq!(css_req.timeout, Some(Duration::from_secs(15)));
        assert!(css_req.insecure);
        assert_eq!(css_req.max_bytes, Some(150 - html.len() as u64));

        // Shared cancellation handle propagates to captured FetchRequest
        cancel.store(true, Ordering::Relaxed);
        assert!(doc_req.is_cancelled());
    }

    #[test]
    fn custom_fetcher_enforcing_max_bytes_aborts_on_total_limit() {
        struct BudgetEnforcingFetcher;

        impl Fetcher for BudgetEnforcingFetcher {
            fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse, MonolithError> {
                if request.url.as_str() == "https://example.com/" {
                    return Ok(FetchResponse {
                        url: request.url.clone(),
                        status: 200,
                        headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                        body: b"<html><body><img src=\"/big.png\"></body></html>".to_vec(),
                    });
                }
                let limit = request.max_bytes.unwrap();
                Err(MonolithError::SizeLimitExceeded {
                    url: request.url.to_string(),
                    limit,
                })
            }
        }

        let options = MonolithOptions {
            max_total_size: Some(60),
            silent: true,
            threads: 1,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.set_fetcher(Arc::new(BudgetEnforcingFetcher));

        let result = create_monolithic_document(session, "https://example.com/".to_string());
        assert!(matches!(
            result,
            Err(MonolithError::SizeLimitExceeded { limit: 60, .. })
        ));
    }

    #[test]
    fn fetch_request_new_defaults() {
        let url = Url::parse("https://example.com/").unwrap();
        let req = FetchRequest::new(url.clone());

        assert_eq!(req.url, url);
        assert!(req.headers.is_empty());
        assert!(req.basic_auth.is_none());
        assert!(req.timeout.is_none());
        assert!(!req.insecure);
        assert!(req.max_bytes.is_none());
        assert!(!req.is_cancelled());
    }

    #[test]
    fn parse_header_splits_and_trims() {
        assert_eq!(
            parse_header("Accept-Language: en-US, en;q=0.9"),
            Ok(("Accept-Language".to_string(), "en-US, en;q=0.9".to_string()))
        );
        assert_eq!(
            parse_header("Authorization: Bearer abc:def"),
            Ok(("Authorization".to_string(), "Bearer abc:def".to_string()))
        );
        assert_eq!(
            parse_header("  X-Empty :   "),
            Ok(("X-Empty".to_string(), "".to_string()))
        );
    }

    #[test]
    fn origin_scoped_headers_do_not_leak_to_third_party_or_redirects() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                body: b"<!doctype html><html><head>\
                    <link rel=\"stylesheet\" href=\"/own.css\">\
                    <link rel=\"stylesheet\" href=\"https://cdn.other.com/ext.css\">\
                    <link rel=\"stylesheet\" href=\"/redir.css\">\
                    </head><body>ok</body></html>"
                    .to_vec(),
            },
        );
        responses.insert(
            "https://example.com/own.css".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/own.css").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/css".to_string())],
                body: b"body{color:black}".to_vec(),
            },
        );
        responses.insert(
            "https://cdn.other.com/ext.css".to_string(),
            FetchResponse {
                url: Url::parse("https://cdn.other.com/ext.css").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/css".to_string())],
                body: b"@import url(\"https://cdn.other.com/nested.css\");".to_vec(),
            },
        );
        responses.insert(
            "https://cdn.other.com/nested.css".to_string(),
            FetchResponse {
                url: Url::parse("https://cdn.other.com/nested.css").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/css".to_string())],
                body: b"p{color:green}".to_vec(),
            },
        );
        responses.insert(
            "https://example.com/redir.css".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/redir.css").unwrap(),
                status: 302,
                headers: vec![(
                    "Location".to_string(),
                    "https://other.net/final.css".to_string(),
                )],
                body: vec![],
            },
        );
        responses.insert(
            "https://other.net/final.css".to_string(),
            FetchResponse {
                url: Url::parse("https://other.net/final.css").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/css".to_string())],
                body: b"a{color:blue}".to_vec(),
            },
        );

        let requests: Arc<Mutex<Vec<FetchRequest>>> = Arc::new(Mutex::new(vec![]));
        let fetcher = Arc::new(MockFetcher {
            responses,
            requests: Arc::clone(&requests),
        });
        let options = MonolithOptions {
            headers: vec![
                ("Accept-Language".to_string(), "de-DE".to_string()),
                ("Authorization".to_string(), "Bearer top-secret".to_string()),
                ("Cookie".to_string(), "sid=cli-only".to_string()),
                ("Host".to_string(), "internal.example".to_string()),
            ],
            silent: true,
            threads: 2,
            ..Default::default()
        };
        let mut session = Session::new(Some(Cache::new(0, None)), None, options).unwrap();
        session.set_fetcher(fetcher);

        create_monolithic_document(session, "https://example.com/".to_string()).unwrap();

        let requests = requests.lock().unwrap();
        let header_of = |url: &str, name: &str| -> Option<String> {
            requests
                .iter()
                .find(|req| req.url.as_str() == url)
                .and_then(|req| {
                    req.headers
                        .iter()
                        .find(|(h, _)| h.eq_ignore_ascii_case(name))
                        .map(|(_, v)| v.clone())
                })
        };

        for own_url in [
            "https://example.com/",
            "https://example.com/own.css",
            "https://example.com/redir.css",
        ] {
            assert_eq!(
                header_of(own_url, "accept-language").as_deref(),
                Some("de-DE")
            );
            assert_eq!(
                header_of(own_url, "authorization").as_deref(),
                Some("Bearer top-secret")
            );
            assert_eq!(
                header_of(own_url, "cookie").as_deref(),
                Some("sid=cli-only")
            );
            assert_eq!(
                header_of(own_url, "host").as_deref(),
                Some("internal.example")
            );
        }

        for third_party_url in [
            "https://cdn.other.com/ext.css",
            "https://cdn.other.com/nested.css",
            "https://other.net/final.css",
        ] {
            assert_eq!(
                header_of(third_party_url, "accept-language").as_deref(),
                Some("de-DE")
            );
            assert_eq!(header_of(third_party_url, "authorization"), None);
            assert_eq!(header_of(third_party_url, "cookie"), None);
            assert_eq!(header_of(third_party_url, "host"), None);
        }
    }

    #[test]
    fn custom_cookie_header_merges_with_cookie_jar_and_overrides_overlaps() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                body: b"<!doctype html><html><head>\
                    <link rel=\"stylesheet\" href=\"https://cdn.other.com/ext.css\">\
                    </head><body>ok</body></html>"
                    .to_vec(),
            },
        );
        responses.insert(
            "https://cdn.other.com/ext.css".to_string(),
            FetchResponse {
                url: Url::parse("https://cdn.other.com/ext.css").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/css".to_string())],
                body: b"body{}".to_vec(),
            },
        );

        let requests: Arc<Mutex<Vec<FetchRequest>>> = Arc::new(Mutex::new(vec![]));
        let fetcher = Arc::new(MockFetcher {
            responses,
            requests: Arc::clone(&requests),
        });
        let cookies = vec![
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
                name: "cdn".to_string(),
                value: "1".to_string(),
            },
        ];
        let options = MonolithOptions {
            headers: vec![
                ("Cookie".to_string(), "shared=from-cli; extra=2".to_string()),
                ("Cookie".to_string(), "second=3".to_string()),
            ],
            silent: true,
            threads: 1,
            ..Default::default()
        };
        let mut session = Session::new(None, Some(cookies), options).unwrap();
        session.set_fetcher(fetcher);

        create_monolithic_document(session, "https://example.com/".to_string()).unwrap();

        let requests = requests.lock().unwrap();
        let cookie_of = |url: &str| -> Option<String> {
            requests
                .iter()
                .find(|req| req.url.as_str() == url)
                .and_then(|req| {
                    req.headers
                        .iter()
                        .find(|(h, _)| h.eq_ignore_ascii_case("cookie"))
                        .map(|(_, v)| v.clone())
                })
        };

        assert_eq!(
            cookie_of("https://example.com/").as_deref(),
            Some("shared=from-cli; kept=yes; extra=2; second=3")
        );
        assert_eq!(
            cookie_of("https://cdn.other.com/ext.css").as_deref(),
            Some("cdn=1")
        );
    }

    #[test]
    fn custom_cookie_header_preserves_unoverridden_duplicate_jar_cookies() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/app".to_string(),
            FetchResponse {
                url: Url::parse("https://example.com/app").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                body: b"<!doctype html><html><body>ok</body></html>".to_vec(),
            },
        );

        let requests: Arc<Mutex<Vec<FetchRequest>>> = Arc::new(Mutex::new(vec![]));
        let fetcher = Arc::new(MockFetcher {
            responses,
            requests: Arc::clone(&requests),
        });
        let cookies = vec![
            Cookie {
                domain: "example.com".to_string(),
                include_subdomains: false,
                path: "/app".to_string(),
                https_only: true,
                expires: 0,
                name: "sid".to_string(),
                value: "app".to_string(),
            },
            Cookie {
                domain: "example.com".to_string(),
                include_subdomains: false,
                path: "/".to_string(),
                https_only: true,
                expires: 0,
                name: "sid".to_string(),
                value: "root".to_string(),
            },
        ];
        let options = MonolithOptions {
            headers: vec![("Cookie".to_string(), "extra=1".to_string())],
            silent: true,
            threads: 1,
            ..Default::default()
        };
        let mut session = Session::new(None, Some(cookies), options).unwrap();
        session.set_fetcher(fetcher);

        create_monolithic_document(session, "https://example.com/app".to_string()).unwrap();

        let requests = requests.lock().unwrap();
        let cookie = requests[0]
            .headers
            .iter()
            .find(|(h, _)| h.eq_ignore_ascii_case("cookie"))
            .map(|(_, v)| v.as_str());
        assert_eq!(cookie, Some("sid=app; sid=root; extra=1"));
    }

    #[test]
    fn shared_cache_separates_scoped_header_and_anonymous_fetches() {
        struct AuthAwareFetcher;

        impl Fetcher for AuthAwareFetcher {
            fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse, MonolithError> {
                let has_auth = request.headers.iter().any(|(name, value)| {
                    name.eq_ignore_ascii_case("authorization") && value == "Bearer tok"
                });
                match request.url.as_str() {
                    "https://a.example/" => Ok(FetchResponse {
                        url: request.url.clone(),
                        status: 200,
                        headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                        body: b"<!doctype html><html><head>\
                            <link rel=\"stylesheet\" href=\"https://b.example/style.css\">\
                            </head><body>A</body></html>"
                            .to_vec(),
                    }),
                    "https://b.example/" => Ok(FetchResponse {
                        url: request.url.clone(),
                        status: 200,
                        headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                        body: b"<!doctype html><html><head>\
                            <link rel=\"stylesheet\" href=\"/style.css\">\
                            </head><body>B</body></html>"
                            .to_vec(),
                    }),
                    "https://b.example/style.css" => Ok(FetchResponse {
                        url: request.url.clone(),
                        status: 200,
                        headers: vec![("Content-Type".to_string(), "text/css".to_string())],
                        body: match has_auth {
                            true => b"body{color:auth}".to_vec(),
                            false => b"body{color:anon}".to_vec(),
                        },
                    }),
                    _ => Err(MonolithError::HttpStatus {
                        url: request.url.to_string(),
                        status: 404,
                    }),
                }
            }
        }

        for order in [
            ["https://a.example/", "https://b.example/"],
            ["https://b.example/", "https://a.example/"],
        ] {
            let cache = Cache::new(0, None);
            let options = MonolithOptions {
                headers: vec![("Authorization".to_string(), "Bearer tok".to_string())],
                silent: true,
                threads: 2,
                ..Default::default()
            };
            let mut docs = HashMap::new();
            for target in order {
                let mut session = Session::new(Some(cache.clone()), None, options.clone()).unwrap();
                session.set_fetcher(Arc::new(AuthAwareFetcher));
                let doc = create_monolithic_document(session, target.to_string()).unwrap();
                docs.insert(target, String::from_utf8(doc.data).unwrap());
            }

            assert!(docs["https://a.example/"].contains("body{color:anon}"));
            assert!(!docs["https://a.example/"].contains("body{color:auth}"));
            assert!(docs["https://b.example/"].contains("body{color:auth}"));
            assert!(!docs["https://b.example/"].contains("body{color:anon}"));
        }
    }

    #[test]
    fn pinned_target_origin_withholds_scoped_headers_on_redirected_save() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://b.example/landed".to_string(),
            FetchResponse {
                url: Url::parse("https://b.example/landed").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/html".to_string())],
                body: b"<!doctype html><html><head>\
                    <link rel=\"stylesheet\" href=\"/app.css\">\
                    </head><body>ok</body></html>"
                    .to_vec(),
            },
        );
        responses.insert(
            "https://b.example/app.css".to_string(),
            FetchResponse {
                url: Url::parse("https://b.example/app.css").unwrap(),
                status: 200,
                headers: vec![("Content-Type".to_string(), "text/css".to_string())],
                body: b"body{}".to_vec(),
            },
        );

        let requests: Arc<Mutex<Vec<FetchRequest>>> = Arc::new(Mutex::new(vec![]));
        let fetcher = Arc::new(MockFetcher {
            responses,
            requests: Arc::clone(&requests),
        });
        let options = MonolithOptions {
            headers: vec![("Authorization".to_string(), "Bearer secret".to_string())],
            remove_images: true,
            silent: true,
            threads: 2,
            ..Default::default()
        };
        let mut session = Session::new(Some(Cache::new(0, None)), None, options).unwrap();
        session.set_fetcher(fetcher);
        session.set_target_origin(&Url::parse("https://a.example/start").unwrap());

        create_monolithic_document(session, "https://b.example/landed".to_string()).unwrap();

        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        for req in requests.iter() {
            assert!(
                !req.headers
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("authorization")),
                "unexpected authorization on {}",
                req.url
            );
        }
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
    use monolith::core::{MonolithError, MonolithOptions};
    use monolith::net::parse_header;
    use monolith::session::Session;

    #[test]
    fn reject_malformed_header_strings() {
        assert!(parse_header("NoColon").is_err());
        assert!(parse_header(": value").is_err());
        assert!(parse_header("bad name: value").is_err());
        assert!(parse_header("X-Test: bad\r\nvalue").is_err());
    }

    #[test]
    fn reject_invalid_header_name() {
        let options = MonolithOptions {
            headers: vec![("bad header".to_string(), "value".to_string())],
            silent: true,
            ..Default::default()
        };

        assert!(matches!(
            Session::new(None, None, options),
            Err(MonolithError::InvalidInput(_))
        ));
    }

    #[test]
    fn reject_invalid_header_value() {
        let options = MonolithOptions {
            headers: vec![("X-Custom".to_string(), "bad\r\nvalue".to_string())],
            silent: true,
            ..Default::default()
        };

        assert!(matches!(
            Session::new(None, None, options),
            Err(MonolithError::InvalidInput(_))
        ));
    }
}
