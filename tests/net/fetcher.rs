//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use monolith::cache::Cache;
    use monolith::core::{MonolithError, MonolithOptions, create_monolithic_document};
    use monolith::net::{FetchRequest, FetchResponse, Fetcher};
    use monolith::replay::SNAPSHOT_SCRIPT;
    use monolith::session::{MonolithEvent, Session};
    use monolith::url::Url;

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
    use monolith::session::Session;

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
