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

    use reqwest::Url;

    use monolith::{
        MonolithError, MonolithEvent, MonolithOptions, SNAPSHOT_SCRIPT, SavedDocument, Session,
        create_monolithic_document, create_monolithic_document_from_data,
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
}
