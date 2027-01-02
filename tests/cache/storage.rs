//  ██████╗  █████╗ ███████╗███████╗██╗███╗   ██╗ ██████╗
//  ██╔══██╗██╔══██╗██╔════╝██╔════╝██║████╗  ██║██╔════╝
//  ██████╔╝███████║███████╗███████╗██║██╔██╗ ██║██║  ███╗
//  ██╔═══╝ ██╔══██║╚════██║╚════██║██║██║╚██╗██║██║   ██║
//  ██║     ██║  ██║███████║███████║██║██║ ╚████║╚██████╔╝
//  ╚═╝     ╚═╝  ╚═╝╚══════╝╚══════╝╚═╝╚═╝  ╚═══╝ ╚═════╝

#[cfg(test)]
mod passing {
    use std::thread;

    use monolith::cache::{Cache, CacheError};

    #[test]
    fn stores_and_reads_in_memory() {
        let mut cache = Cache::new(0, None);
        cache.set(
            "https://a.test/style.css",
            b"body{}",
            "text/css".to_string(),
            "utf-8".to_string(),
        );

        assert!(cache.contains_key("https://a.test/style.css"));
        assert!(!cache.contains_key("https://a.test/missing.css"));
        assert_eq!(
            cache.get("https://a.test/style.css"),
            Ok((
                b"body{}".to_vec(),
                "text/css".to_string(),
                "utf-8".to_string()
            ))
        );
        assert_eq!(
            cache.get("https://a.test/missing.css"),
            Err(CacheError::NotFound)
        );
    }

    #[test]
    fn keeps_final_url_and_policy() {
        let mut cache = Cache::new(0, None);
        let key = "https://a.test/old";
        cache.set_with_final_url(
            key,
            b"<p>hi</p>",
            "text/html".to_string(),
            "utf-8".to_string(),
            Some("https://a.test/new".to_string()),
        );
        cache.set_policy(key, Some("default-src 'self'".to_string()));

        assert_eq!(
            cache.get_with_final_url(key),
            Ok((
                b"<p>hi</p>".to_vec(),
                "text/html".to_string(),
                "utf-8".to_string(),
                Some("https://a.test/new".to_string()),
            ))
        );
        assert_eq!(cache.policy(key), Some("default-src 'self'".to_string()));

        // Replacing with None clears any stale policy
        cache.set_policy(key, None);
        assert_eq!(cache.policy(key), None);
    }

    #[test]
    fn clones_share_data_across_threads() {
        let mut cache = Cache::new(0, None);
        cache.set(
            "https://a.test/img.png",
            &[42; 512],
            "image/png".to_string(),
            "".to_string(),
        );

        thread::scope(|scope| {
            let handles: Vec<_> = (0..4)
                .map(|_| {
                    let shared = cache.clone();
                    scope.spawn(move || {
                        let (data, media_type, charset) =
                            shared.get("https://a.test/img.png").unwrap();
                        assert_eq!(data, vec![42; 512]);
                        assert_eq!(media_type, "image/png");
                        assert_eq!(charset, "");
                    })
                })
                .collect();
            for handle in handles {
                handle.join().unwrap();
            }
        });
    }

    #[test]
    fn falls_back_to_memory_when_db_cannot_be_created() {
        let dir = tempfile::tempdir().unwrap();
        let impossible_path = dir.path().join("missing-dir").join("cache.redb");
        let mut cache = Cache::new(4, Some(impossible_path.display().to_string()));
        cache.set(
            "https://a.test/big.bin",
            &[9; 1024],
            "application/octet-stream".to_string(),
            "".to_string(),
        );

        assert_eq!(
            cache.get("https://a.test/big.bin"),
            Ok((
                vec![9; 1024],
                "application/octet-stream".to_string(),
                "".to_string(),
            ))
        );
    }

    #[cfg(feature = "disk-cache")]
    #[test]
    fn stores_large_assets_in_anonymous_temp_file() {
        let file = tempfile::tempfile().unwrap();
        let mut cache = Cache::from_file(4, file);

        // Small asset stays in memory; large asset goes to the on-disk database
        cache.set(
            "https://a.test/small",
            b"abc",
            "text/plain".to_string(),
            "utf-8".to_string(),
        );
        cache.set(
            "https://a.test/large",
            &[7; 10_000],
            "application/octet-stream".to_string(),
            "".to_string(),
        );

        assert_eq!(cache.get("https://a.test/small").unwrap().0, b"abc");
        assert_eq!(
            cache.get("https://a.test/large").unwrap().0,
            vec![7; 10_000]
        );

        // Overwriting an on-disk entry with a smaller one serves the new bytes
        cache.set(
            "https://a.test/large",
            b"xy",
            "text/plain".to_string(),
            "utf-8".to_string(),
        );
        assert_eq!(cache.get("https://a.test/large").unwrap().0, b"xy");
    }

    #[cfg(feature = "disk-cache")]
    #[test]
    fn stores_large_assets_at_explicit_path() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut cache = Cache::new(4, Some(file.path().display().to_string()));
        cache.set(
            "https://a.test/large",
            &[5; 10_000],
            "application/octet-stream".to_string(),
            "".to_string(),
        );

        assert_eq!(
            cache.get("https://a.test/large").unwrap().0,
            vec![5; 10_000]
        );
    }
}
