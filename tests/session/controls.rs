//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use std::env;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use monolith::url::Url;
    use monolith::{
        FetchRequest, FetchResponse, Fetcher, MonolithError, MonolithEvent, MonolithOptions,
        MonolithOutputFormat, SNAPSHOT_SCRIPT, SavedDocument, Session, create_monolithic_document,
        create_monolithic_document_from_data,
    };

    fn fixture_url(name: &str) -> Url {
        let path = env::current_dir()
            .unwrap()
            .join("tests/_data_/basic")
            .join(name);
        Url::from_file_path(path).unwrap()
    }

    #[test]
    fn cancel_before_save() {
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        session.set_cancel(cancel);

        assert!(session.is_cancelled());
        let result = create_monolithic_document_from_data(
            session,
            b"<html><body>hi</body></html>".to_vec(),
            None,
            None,
        );
        assert!(matches!(result, Err(MonolithError::Cancelled)));
    }

    #[test]
    fn cancel_mid_save_via_observer() {
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        session.set_cancel(Arc::clone(&cancel));
        session.set_observer(Arc::new(move |event| {
            if matches!(event, MonolithEvent::Fetching { .. }) {
                cancel.store(true, Ordering::Relaxed);
            }
        }));

        let target = fixture_url("local-file.html").to_string();
        let result = create_monolithic_document(session, target);
        assert!(matches!(result, Err(MonolithError::Cancelled)));
    }

    #[test]
    fn max_asset_size_rejects_oversized_file() {
        let options = MonolithOptions {
            silent: true,
            max_asset_size: Some(60),
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        let events: Arc<Mutex<Vec<MonolithEvent>>> = Arc::new(Mutex::new(vec![]));
        let log = Arc::clone(&events);
        session.set_observer(Arc::new(move |event| {
            log.lock().unwrap().push(event);
        }));

        let parent = fixture_url("local-file.html");
        // local-style.css is 54 bytes (within limit)
        assert!(
            session
                .retrieve_asset(&parent, &fixture_url("local-style.css"))
                .is_ok()
        );
        // local-script.js is 82 bytes (over 60-byte limit)
        let err = session
            .retrieve_asset(&parent, &fixture_url("local-script.js"))
            .unwrap_err();
        assert!(matches!(
            err,
            MonolithError::SizeLimitExceeded { limit: 60, .. }
        ));

        let events = events.lock().unwrap();
        let saw_fetched = events
            .iter()
            .any(|event| matches!(event, MonolithEvent::Fetched { bytes: 54, .. }));
        let saw_failed = events.iter().any(|event| {
            matches!(
                event,
                MonolithEvent::Failed { url, .. } if url.ends_with("local-script.js")
            )
        });
        assert!(saw_fetched);
        assert!(saw_failed);
    }

    #[test]
    fn max_total_size_aborts_save() {
        let options = MonolithOptions {
            silent: true,
            max_total_size: Some(550),
            ..Default::default()
        };
        let session = Session::new(None, None, options).unwrap();

        // local-file.html is 512 bytes; embedding local-style.css (54 bytes) exceeds 550
        let target = fixture_url("local-file.html").to_string();
        let result = create_monolithic_document(session, target);
        assert!(matches!(
            result,
            Err(MonolithError::SizeLimitExceeded { limit: 550, .. })
        ));
    }

    #[test]
    fn observer_reports_fetched_and_failed_assets() {
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        let events: Arc<Mutex<Vec<MonolithEvent>>> = Arc::new(Mutex::new(vec![]));
        let log = Arc::clone(&events);
        session.set_observer(Arc::new(move |event| {
            log.lock().unwrap().push(event);
        }));

        let target = fixture_url("local-file.html").to_string();
        let doc: SavedDocument = create_monolithic_document(session, target).unwrap();

        assert!(!SNAPSHOT_SCRIPT.is_empty());
        assert_eq!(doc.title.as_deref(), Some("Local HTML file"));
        assert_eq!(doc.encoding.as_deref(), Some("utf-8"));
        assert!(
            doc.failed_assets
                .iter()
                .any(|asset| asset.url.ends_with("local-style-does-not-exist.css"))
        );

        let events = events.lock().unwrap();
        let saw_style = events.iter().any(|event| {
            matches!(
                event,
                MonolithEvent::Fetched { url, .. } if url.ends_with("local-style.css")
            )
        });
        let saw_missing = events.iter().any(|event| {
            matches!(
                event,
                MonolithEvent::Failed { url, .. } if url.ends_with("local-style-does-not-exist.css")
            )
        });
        assert!(saw_style);
        assert!(saw_missing);
    }

    #[test]
    fn data_url_target_respects_max_total_size() {
        let options = MonolithOptions {
            silent: true,
            max_total_size: Some(10),
            ..Default::default()
        };
        let session = Session::new(None, None, options).unwrap();

        let result = create_monolithic_document(
            session,
            "data:text/html,<html><body>exceeds ten bytes</body></html>".to_string(),
        );
        assert!(matches!(
            result,
            Err(MonolithError::SizeLimitExceeded { limit: 10, .. })
        ));
    }

    #[test]
    fn csp_and_integrity_rejections_recorded_as_failed_assets() {
        let options = MonolithOptions {
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        let events: Arc<Mutex<Vec<MonolithEvent>>> = Arc::new(Mutex::new(vec![]));
        let log = Arc::clone(&events);
        session.set_observer(Arc::new(move |event| {
            log.lock().unwrap().push(event);
        }));
        session.add_asset(
            &Url::parse("https://example.com/bad.js").unwrap(),
            &b"console.log(1);".to_vec(),
            "text/javascript".to_string(),
            "utf-8".to_string(),
        );
        session.go_offline();

        let html = b"<html><head>\
            <meta http-equiv=\"Content-Security-Policy\" content=\"img-src 'none'\">\
            <script src=\"https://example.com/bad.js\" integrity=\"sha256-AAAA\"></script>\
            </head><body><img src=\"https://example.com/blocked.png\"></body></html>";
        let doc = create_monolithic_document_from_data(
            session,
            html.to_vec(),
            Some("utf-8".to_string()),
            Some("https://example.com/".to_string()),
        )
        .unwrap();

        assert!(doc.failed_assets.iter().any(|asset| {
            asset.url == "https://example.com/blocked.png"
                && asset.reason == "blocked by Content Security Policy"
        }));
        assert!(doc.failed_assets.iter().any(|asset| {
            asset.url == "https://example.com/bad.js" && asset.reason == "integrity check failed"
        }));

        let events = events.lock().unwrap();
        let saw_csp = events.iter().any(|event| {
            matches!(
                event,
                MonolithEvent::Failed { url, .. } if url == "https://example.com/blocked.png"
            )
        });
        let saw_integrity = events.iter().any(|event| {
            matches!(
                event,
                MonolithEvent::Failed { url, .. } if url == "https://example.com/bad.js"
            )
        });
        assert!(saw_csp);
        assert!(saw_integrity);
    }

    #[test]
    fn mhtml_deferred_fetch_abort_returns_error() {
        struct BigImageFetcher;

        impl Fetcher for BigImageFetcher {
            fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse, MonolithError> {
                Ok(FetchResponse {
                    url: request.url.clone(),
                    status: 200,
                    headers: vec![("Content-Type".to_string(), "image/png".to_string())],
                    body: vec![0u8; 200],
                })
            }
        }

        let options = MonolithOptions {
            output_format: MonolithOutputFormat::MHTML,
            max_total_size: Some(120),
            silent: true,
            ..Default::default()
        };
        let mut session = Session::new(None, None, options).unwrap();
        session.set_fetcher(Arc::new(BigImageFetcher));

        let html = b"<html><body><img src=\"https://example.com/big.png\"></body></html>";
        let result = create_monolithic_document_from_data(
            session,
            html.to_vec(),
            Some("utf-8".to_string()),
            Some("https://example.com/".to_string()),
        );
        assert!(matches!(
            result,
            Err(MonolithError::SizeLimitExceeded { limit: 120, .. })
        ));
    }
}
