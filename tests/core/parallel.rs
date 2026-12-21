#[cfg(test)]
mod passing {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use monolith::core::{run_parallel_by_host, scaled_session_threads, target_host_key};

    #[test]
    fn host_key_normalizes_http_and_ignores_local() {
        assert_eq!(
            target_host_key("https://Example.COM/page"),
            Some("example.com".to_string())
        );
        assert_eq!(
            target_host_key("http://example.com:8080/other"),
            Some("example.com".to_string())
        );
        assert_eq!(target_host_key("data:text/html,hello"), None);
        assert_eq!(target_host_key("-"), None);
    }

    #[test]
    fn scales_session_threads_within_budget() {
        assert_eq!(scaled_session_threads(30, 1), 30);
        assert_eq!(scaled_session_threads(30, 2), 15);
        assert_eq!(scaled_session_threads(30, 4), 7);
        assert_eq!(scaled_session_threads(0, 4), 0);
        assert_eq!(scaled_session_threads(2, 4), 2);
    }

    #[test]
    fn preserves_order_and_serializes_same_host() {
        let active_a = AtomicUsize::new(0);
        let max_a = AtomicUsize::new(0);
        let active_b = AtomicUsize::new(0);
        let max_b = AtomicUsize::new(0);

        let items = vec![
            (Some("a.example".to_string()), 0usize),
            (Some("a.example".to_string()), 1),
            (Some("b.example".to_string()), 2),
            (Some("a.example".to_string()), 3),
            (Some("b.example".to_string()), 4),
            (None, 5),
        ];

        let results = run_parallel_by_host(items, 4, |index, value| {
            let (active, max) = match value {
                0 | 1 | 3 => (Some(&active_a), Some(&max_a)),
                2 | 4 => (Some(&active_b), Some(&max_b)),
                _ => (None, None),
            };
            if let (Some(active), Some(max)) = (active, max) {
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                max.fetch_max(now, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(10));
                active.fetch_sub(1, Ordering::SeqCst);
            }
            (index, value * 10)
        });

        assert_eq!(max_a.load(Ordering::SeqCst), 1);
        assert_eq!(max_b.load(Ordering::SeqCst), 1);
        assert_eq!(
            results,
            vec![(0, 0), (1, 10), (2, 20), (3, 30), (4, 40), (5, 50)]
        );
    }

    #[test]
    fn runs_distinct_hosts_concurrently() {
        let barrier = Barrier::new(2);
        let items = vec![
            (Some("a.example".to_string()), "a"),
            (Some("b.example".to_string()), "b"),
        ];

        let results = run_parallel_by_host(items, 2, |_, label| {
            barrier.wait();
            label
        });

        assert_eq!(results, vec!["a", "b"]);
    }
}
